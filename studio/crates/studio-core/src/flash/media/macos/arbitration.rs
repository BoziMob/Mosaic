use std::cell::Cell;
use std::collections::BTreeSet;
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{Identity, whole_disk_name};

type CfRef = *const c_void;
type Completion = unsafe extern "C" fn(disk: CfRef, dissenter: CfRef, context: *mut c_void);
type Approval = unsafe extern "C" fn(disk: CfRef, context: *mut c_void) -> CfRef;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: CfRef;
    fn CFRunLoopGetCurrent() -> CfRef;
    fn CFRunLoopRunInMode(mode: CfRef, seconds: f64, return_after_source: u8) -> i32;
    fn CFRelease(object: CfRef);
}

#[link(name = "DiskArbitration", kind = "framework")]
unsafe extern "C" {
    fn DASessionCreate(allocator: CfRef) -> CfRef;
    fn DASessionScheduleWithRunLoop(session: CfRef, run_loop: CfRef, mode: CfRef);
    fn DASessionUnscheduleFromRunLoop(session: CfRef, run_loop: CfRef, mode: CfRef);
    fn DADiskCreateFromIOMedia(allocator: CfRef, session: CfRef, media: u32) -> CfRef;
    fn DADiskGetBSDName(disk: CfRef) -> *const c_char;
    fn DADiskClaim(
        disk: CfRef,
        options: u32,
        release: Option<Approval>,
        release_context: *mut c_void,
        completion: Completion,
        context: *mut c_void,
    );
    fn DADiskUnclaim(disk: CfRef);
    fn DADiskUnmount(disk: CfRef, options: u32, callback: Completion, context: *mut c_void);
    fn DADissenterCreate(allocator: CfRef, status: i32, message: CfRef) -> CfRef;
    fn DADissenterGetStatus(dissenter: CfRef) -> i32;
    fn DARegisterDiskMountApprovalCallback(
        session: CfRef,
        matching: CfRef,
        callback: Approval,
        context: *mut c_void,
    );
    fn DARegisterDiskUnmountApprovalCallback(
        session: CfRef,
        matching: CfRef,
        callback: Approval,
        context: *mut c_void,
    );
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOBSDNameMatching(main_port: u32, options: u32, name: *const c_char) -> CfRef;
    fn IOServiceGetMatchingService(main_port: u32, matching: CfRef) -> u32;
    fn IORegistryEntryGetRegistryEntryID(entry: u32, id: *mut u64) -> i32;
    fn IOObjectRelease(object: u32) -> i32;
}

const DA_BUSY: i32 = 0xf8da0002_u32 as i32;
const DA_NOT_MOUNTED: i32 = 0xf8da0007_u32 as i32;
const DA_UNMOUNT_WHOLE: u32 = 1;

pub(super) struct MediaService(u32);

impl MediaService {
    pub(super) fn lookup(name: &str) -> Option<Self> {
        let name = CString::new(name).ok()?;
        // SAFETY: the name is NUL-terminated and both APIs accept the default I/O Kit port.
        // IOServiceGetMatchingService consumes the non-null matching dictionary.
        let service = unsafe {
            let matching = IOBSDNameMatching(0, 0, name.as_ptr());
            if matching.is_null() {
                return None;
            }
            IOServiceGetMatchingService(0, matching)
        };
        (service != 0).then(|| Self(service))
    }

    pub(super) fn id(&self) -> Option<u64> {
        let mut id = 0;
        // SAFETY: self owns an I/O Kit service and id points to a writable u64.
        let result = unsafe { IORegistryEntryGetRegistryEntryID(self.0, &mut id) };
        (result == 0 && id != 0).then_some(id)
    }
}

impl Drop for MediaService {
    fn drop(&mut self) {
        // SAFETY: self owns this reference from IOServiceGetMatchingService.
        unsafe { IOObjectRelease(self.0) };
    }
}

pub(super) struct Claim {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Claim {
    pub(super) fn unmount(identity: &Identity, aliases: &BTreeSet<String>) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let identity = identity.clone();
        let aliases = aliases.clone();
        let (ready, result) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("disk-arbitration".into())
            .spawn(move || {
                // The callbacks and their contexts live on this run loop until unscheduled.
                let claim_completion = Cell::new(None);
                let unmount_completion = Cell::new(None);
                let guard = MountGuard {
                    identity,
                    aliases,
                    unmount_pending: Cell::new(false),
                };
                let session = Session::new(&guard.identity);
                let session = match session {
                    Ok(session) => session,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let operation =
                    session.claim_and_unmount(&guard, &claim_completion, &unmount_completion);
                let succeeded = operation.is_ok();
                if ready.send(operation).is_ok() && succeeded {
                    while !worker_stop.load(Ordering::Acquire) {
                        run_loop(0.1);
                    }
                }
            })
            .map_err(|error| format!("Cannot start macOS disk arbitration: {error}"))?;
        let claim = Self {
            stop,
            worker: Some(worker),
        };
        result
            .recv()
            .map_err(|_| "macOS disk arbitration stopped unexpectedly")??;
        Ok(claim)
    }
}

struct MountGuard {
    identity: Identity,
    aliases: BTreeSet<String>,
    unmount_pending: Cell<bool>,
}

impl MountGuard {
    fn permits_unmount(&self, is_current: impl FnOnce(&Identity) -> bool) -> bool {
        !self.unmount_pending.get() || is_current(&self.identity)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Session {
    session: CfRef,
    disk: CfRef,
    run_loop: CfRef,
}

impl Session {
    fn new(identity: &Identity) -> Result<Self, String> {
        identity.check_current()?;
        let media = MediaService::lookup(&identity.name)
            .filter(|service| service.id() == Some(identity.registry_id))
            .ok_or("The selected card changed before unmounting. Refresh and select it again")?;
        // SAFETY: null uses the default allocator, and the I/O Kit service stays live
        // through DADiskCreateFromIOMedia.
        unsafe {
            let session = DASessionCreate(ptr::null());
            if session.is_null() {
                return Err("Cannot connect to macOS Disk Arbitration".into());
            }
            let disk = DADiskCreateFromIOMedia(ptr::null(), session, media.0);
            if disk.is_null() {
                CFRelease(session);
                return Err("The selected card is unavailable to macOS Disk Arbitration".into());
            }
            let run_loop = CFRunLoopGetCurrent();
            DASessionScheduleWithRunLoop(session, run_loop, kCFRunLoopDefaultMode);
            Ok(Self {
                session,
                disk,
                run_loop,
            })
        }
    }

    fn claim_and_unmount(
        &self,
        guard: &MountGuard,
        claim: &Cell<Option<i32>>,
        unmount: &Cell<Option<i32>>,
    ) -> Result<(), String> {
        // SAFETY: the calling thread runs the callbacks. The three context values remain
        // live until the session is unscheduled and are only accessed by that thread.
        unsafe {
            let context = ptr::from_ref(guard).cast_mut().cast();
            DARegisterDiskMountApprovalCallback(self.session, ptr::null(), deny_mount, context);
            DARegisterDiskUnmountApprovalCallback(
                self.session,
                ptr::null(),
                guard_unmount,
                context,
            );
            DADiskClaim(
                self.disk,
                0,
                None,
                ptr::null_mut(),
                complete,
                ptr::from_ref(claim).cast_mut().cast(),
            );
        }
        wait(claim, "claim the card", false)?;
        guard.identity.check_current()?;
        guard.unmount_pending.set(true);
        // SAFETY: the whole-disk option unmounts the related volumes without forcing them.
        // The completion has the same lifetime and scheduling requirements as the claim.
        unsafe {
            DADiskUnmount(
                self.disk,
                DA_UNMOUNT_WHOLE,
                complete,
                ptr::from_ref(unmount).cast_mut().cast(),
            );
        }
        wait(unmount, "unmount the card", true)?;
        guard.unmount_pending.set(false);
        guard.identity.check_current()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the session was created and scheduled on the current thread and
        // is still on it. Unscheduling ends access to callback context pointers.
        unsafe {
            DADiskUnclaim(self.disk);
            DASessionUnscheduleFromRunLoop(self.session, self.run_loop, kCFRunLoopDefaultMode);
            CFRelease(self.disk);
            CFRelease(self.session);
        }
    }
}

fn wait(
    completion: &Cell<Option<i32>>,
    operation: &str,
    allow_unmounted: bool,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Some(status) = completion.get() {
            return match status {
                0 => Ok(()),
                DA_NOT_MOUNTED if allow_unmounted => Ok(()),
                _ => Err(format!(
                    "macOS could not {operation} (Disk Arbitration status {:08x}). Close apps using the card and retry",
                    status as u32
                )),
            };
        }
        run_loop(0.1);
    }
    Err(format!(
        "macOS timed out trying to {operation}. Close apps using the card and retry"
    ))
}

fn run_loop(seconds: f64) {
    // SAFETY: uses the read-only default mode for the current thread's run loop.
    unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, seconds, 1) };
}

unsafe extern "C" fn complete(_: CfRef, dissenter: CfRef, context: *mut c_void) {
    // SAFETY: Disk Arbitration supplies the Cell reference registered above and either
    // a live dissenter or null for a successful operation.
    unsafe {
        let completion = &*context.cast::<Cell<Option<i32>>>();
        completion.set(Some(if dissenter.is_null() {
            0
        } else {
            DADissenterGetStatus(dissenter)
        }));
    }
}

unsafe extern "C" fn deny_mount(disk: CfRef, context: *mut c_void) -> CfRef {
    // SAFETY: context is the guard registered above, and the BSD name, when present,
    // is a NUL-terminated string owned by the disk object for the callback duration.
    unsafe {
        let guard = &*context.cast::<MountGuard>();
        let name = DADiskGetBSDName(disk);
        if !name.is_null()
            && CStr::from_ptr(name)
                .to_str()
                .ok()
                .and_then(whole_disk_name)
                .is_some_and(|name| guard.aliases.contains(name))
        {
            // Disk Arbitration takes ownership of the dissenter returned here.
            DADissenterCreate(ptr::null(), DA_BUSY, ptr::null())
        } else {
            ptr::null()
        }
    }
}

unsafe extern "C" fn guard_unmount(_: CfRef, context: *mut c_void) -> CfRef {
    // SAFETY: context points to the live MountGuard on the arbitration thread.
    let guard = unsafe { &*context.cast::<MountGuard>() };
    // Disk Arbitration addresses requests by BSD name. A whole-disk request
    // can also reach synthesized volumes under other names. While the request
    // is pending, deny approvals if its selected I/O Kit generation disappears.
    if !guard.permits_unmount(|identity| identity.check_current().is_ok()) {
        // SAFETY: Disk Arbitration takes ownership of the newly created dissenter.
        return unsafe { DADissenterCreate(ptr::null(), DA_BUSY, ptr::null()) };
    }
    ptr::null()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denies_unmount_when_the_pending_target_changes_generation() {
        let guard = MountGuard {
            identity: Identity {
                registry_id: 42,
                ..Identity::fixture()
            },
            aliases: BTreeSet::new(),
            unmount_pending: Cell::new(true),
        };
        assert!(guard.permits_unmount(|identity| identity.registry_id == 42));
        assert!(!guard.permits_unmount(|identity| identity.registry_id == 43));
        guard.unmount_pending.set(false);
        assert!(guard.permits_unmount(|_| panic!("no unmount is pending")));
    }
}
