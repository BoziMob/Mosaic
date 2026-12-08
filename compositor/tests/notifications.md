# Notification overlay acceptance

## Linux build

From the repository root on Linux with the project's Qt development packages
(including WaylandClient and GuiPrivate), PAM, systemd, Wayland and Weston 15
development files installed, build both ends of the same protocol revision.

```sh
cmake -S compositor -B build/compositor-tests -DMOSAIC_BUILD_WESTON_MODULE=ON -DBUILD_TESTING=ON
cmake --build build/compositor-tests --parallel
ctest --test-dir build/compositor-tests --output-on-failure
cmake -S shell -B build/shell-tests -DMOSAIC_WAYLAND_CONTROL=ON -DBUILD_TESTING=ON
cmake --build build/shell-tests --parallel
ctest --test-dir build/shell-tests --output-on-failure
```

## QEMU interaction check

Build `mc:qemu-dev:mosaic-image` and boot that image following the
[QEMU instructions](../../docs/building.rst#graphical-session-and-qemu).
Use the graphical session for input and the root serial console to post.
Record the revision, image, output size and result for each case.

```sh
sender=$(systemctl show --property=User --value example-application-telemetry.service)
post() {
    test -n "$sender" && systemd-run --quiet --wait --pipe --collect --uid="$sender" \
        /usr/bin/busctl --system call org.mosaic.Notifications /org/mosaic/Notifications \
        org.mosaic.Notifications1 PostNotification ssss example-application "$1" "Review the telemetry reading." "$2"
}
```

1. Unlock to Home with Example Application stopped. Run `post Inspection critical`.
   Check title, text and CRITICAL label. Close it and confirm
   `pidof example-application` finds no process. Post again and choose Handle.
   Confirm its inspection window opens.
2. Record `pidof example-application`. Run `post First normal`, `post Second normal`
   and `post Urgent critical`, in order. Urgent must cover First immediately.
   Close Urgent, then First. Handle Second. Confirm the inspection window has
   keyboard focus and its PID matches the original.
3. Repeat over the running app. Check Tab moves between Close and Handle,
   Space activates the focused button, and pointer and touch activate the
   button under the press. Interact with the app outside the card. Check
   Super+Home while an alert is visible, then dismiss it and check launcher
   focus. Record the lifecycle policy when testing Home.
4. With the app running and a card visible, terminate that app from the
   serial console using `kill -TERM "$app_pid"` after capturing its current
   PID with `app_pid=$(pidof example-application)`. Close the card, check
   launcher focus and manually reopen the app.
5. Press Super+L during an alert. Only the lock screen and eligible critical
   card should be visible. Close outstanding cards, then post a normal alert
   while locked and confirm it waits. Post a critical alert and choose Handle.
   Confirm the card disappears, the password field keeps its text and receives focus,
   and the app stays stopped. A wrong password must leave the device locked. After successful unlock,
   confirm the app opens and the pending normal alert becomes available.
6. Repeat at 480×272 and 272×480 logical output sizes. Check the full card,
   both buttons and password field are reachable. Record unavailable input
   devices separately and repeat touch checks on a touch-equipped target.

## STM32MP135F-DK latency

Use the reference image on the 512 MiB board. Measure on Home, over a running
app, and while a normal alert is visible. For each case, record the image,
display settings, workload, app PID before and after, and time from receipt
of the valid critical event to the first displayed frame containing the entire
critical card. The limit is one second in each case.

One measurement setup uses a test-image GPIO marker at method entry for the
known-valid post. Film its LED and the display together at a known frame rate.
Record the marker and complete-card frame numbers, frame rate and timing
uncertainty. Repeat each case and report individual results. A D-Bus reply
or a Qt paint callback alone cannot establish when the panel showed the card.
