use super::{Entry, MENUS};
use eframe::egui;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::Sel, sel,
};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::{NSObject, NSString, ns_string};
use std::{cell::RefCell, rc::Rc};
use studio_core::Command;

#[derive(Clone, Copy)]
pub(in crate::shell) enum Action {
    Command(Command),
    Quit,
}

struct TargetState {
    action: Action,
    actions: Rc<RefCell<Vec<Action>>>,
    ctx: egui::Context,
}

define_class!(
    // SAFETY: NSObject permits subclassing, and MenuTarget has no custom destructor.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetState]
    struct MenuTarget;

    impl MenuTarget {
        // SAFETY: NSMenuItem calls its action with the sender as the sole argument.
        #[unsafe(method(activateStudioMenuItem:))]
        fn activate(&self, _sender: &NSMenuItem) {
            self.ivars().actions.borrow_mut().push(self.ivars().action);
            self.ivars().ctx.request_repaint();
        }
    }
);

struct Binding {
    item: Retained<NSMenuItem>,
    _target: Retained<MenuTarget>,
    action: Action,
    original_action: Option<Sel>,
}

impl Drop for Binding {
    fn drop(&mut self) {
        // SAFETY: The default application menu uses the responder chain. Its original
        // selector is restored before the explicit target for our action is released.
        unsafe {
            self.item.setTarget(None);
            self.item.setAction(self.original_action);
        }
    }
}

pub(in crate::shell) struct NativeMenu {
    main: Retained<NSMenu>,
    installed: Vec<Retained<NSMenuItem>>,
    bindings: Vec<Binding>,
    actions: Rc<RefCell<Vec<Action>>>,
}

impl NativeMenu {
    pub(in crate::shell) fn install(ctx: &egui::Context) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        // Winit installs its application menu before eframe creates Studio.
        let main = NSApplication::sharedApplication(mtm).mainMenu()?;
        let app_menu = main.itemAtIndex(0)?.submenu()?;
        let standard_item = |selector| {
            app_menu
                .itemArray()
                .iter()
                .find(|item| item.action() == Some(selector))
        };
        let quit = standard_item(sel!(terminate:))?;
        let about = standard_item(sel!(orderFrontStandardAboutPanel:))?;

        let mut native = Self {
            main,
            installed: Vec::new(),
            bindings: Vec::new(),
            actions: Rc::default(),
        };
        native.bind(mtm, ctx, quit, Action::Quit);
        native.bind(mtm, ctx, about, Action::Command(Command::About));

        for (title, entries) in MENUS {
            let title = NSString::from_str(title);
            let submenu = NSMenu::initWithTitle(mtm.alloc(), &title);
            submenu.setAutoenablesItems(false);
            for entry in *entries {
                match entry {
                    Entry::Item(command, label) => {
                        let item = NSMenuItem::new(mtm);
                        item.setTitle(&NSString::from_str(
                            label.unwrap_or_else(|| command.title()),
                        ));
                        // Studio shortcuts belong to egui, which handles editor and text-field
                        // focus. A native key equivalent would intercept those events.
                        item.setKeyEquivalent(ns_string!(""));
                        item.setEnabled(false);
                        submenu.addItem(&item);
                        native.bind(mtm, ctx, item, Action::Command(*command));
                    }
                    Entry::Separator => submenu.addItem(&NSMenuItem::separatorItem(mtm)),
                }
            }
            let item = NSMenuItem::new(mtm);
            item.setTitle(&title);
            item.setSubmenu(Some(&submenu));
            native.main.addItem(&item);
            native.installed.push(item);
        }
        Some(native)
    }

    fn bind(
        &mut self,
        mtm: MainThreadMarker,
        ctx: &egui::Context,
        item: Retained<NSMenuItem>,
        action: Action,
    ) {
        let state = TargetState {
            action,
            actions: self.actions.clone(),
            ctx: ctx.clone(),
        };
        // SAFETY: MenuTarget subclasses NSObject and uses its designated init.
        let target: Retained<MenuTarget> =
            unsafe { msg_send![super(mtm.alloc::<MenuTarget>().set_ivars(state)), init] };
        let original_action = item.action();
        // SAFETY: The target implements this selector and stays alive in the binding.
        unsafe {
            item.setTarget(Some(&target));
            item.setAction(Some(sel!(activateStudioMenuItem:)));
        }
        self.bindings.push(Binding {
            item,
            _target: target,
            action,
            original_action,
        });
    }

    pub(in crate::shell) fn take_actions(&self) -> Vec<Action> {
        self.actions.take()
    }

    pub(in crate::shell) fn refresh(&self, enabled: impl Fn(Command) -> bool) {
        for binding in &self.bindings {
            if let Action::Command(command) = binding.action {
                binding.item.setEnabled(enabled(command));
            }
        }
    }
}

impl Drop for NativeMenu {
    fn drop(&mut self) {
        for item in &self.installed {
            self.main.removeItem(item);
        }
    }
}
