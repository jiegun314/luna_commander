#[cfg(target_os = "macos")]
mod imp {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Sel};
    use objc2::{class, define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
    use objc2_foundation::{NSObject, NSString};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    const CMD_MASK: usize = 1 << 20;
    const OPT_MASK: usize = 1 << 19;

    static MENU_INSTALLED: AtomicBool = AtomicBool::new(false);
    static OPEN_ABOUT_FLAG: AtomicBool = AtomicBool::new(false);
    static CHECK_UPDATES_FLAG: AtomicBool = AtomicBool::new(false);
    static REPAINT_CTX: OnceLock<egui::Context> = OnceLock::new();

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "LunaMacosMenuTarget"]
        struct MenuTarget;

        impl MenuTarget {
            #[unsafe(method(openAbout:))]
            fn open_about(&self, _sender: Option<&AnyObject>) {
                OPEN_ABOUT_FLAG.store(true, Ordering::Release);
                if let Some(ctx) = REPAINT_CTX.get() {
                    ctx.request_repaint();
                }
            }

            #[unsafe(method(checkUpdates:))]
            fn check_updates(&self, _sender: Option<&AnyObject>) {
                CHECK_UPDATES_FLAG.store(true, Ordering::Release);
                if let Some(ctx) = REPAINT_CTX.get() {
                    ctx.request_repaint();
                }
            }
        }
    );

    impl MenuTarget {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            unsafe { msg_send![Self::alloc(mtm), init] }
        }
    }

    unsafe fn make_menu_item(
        title: &str,
        action: Option<Sel>,
        key: &str,
        target: Option<*const AnyObject>,
        modifier_mask: Option<usize>,
    ) -> *mut AnyObject {
        let title_ns = NSString::from_str(title);
        let key_ns = NSString::from_str(key);
        let alloc: *mut AnyObject = unsafe { msg_send![class!(NSMenuItem), alloc] };
        let item: *mut AnyObject = unsafe {
            msg_send![
                alloc,
                initWithTitle: &*title_ns,
                action: action,
                keyEquivalent: &*key_ns
            ]
        };
        if let Some(t) = target {
            unsafe {
                let _: () = msg_send![item, setTarget: t];
            }
        }
        if let Some(mask) = modifier_mask {
            unsafe {
                let _: () = msg_send![item, setKeyEquivalentModifierMask: mask];
            }
        }
        item
    }

    pub fn install_once(ctx: &egui::Context) {
        if MENU_INSTALLED.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = REPAINT_CTX.set(ctx.clone());
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };

        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let main_menu: *mut AnyObject = msg_send![app, mainMenu];
            if main_menu.is_null() {
                return;
            }
            let count: isize = msg_send![main_menu, numberOfItems];
            if count <= 0 {
                return;
            }
            let app_menu_item: *mut AnyObject = msg_send![main_menu, itemAtIndex: 0isize];
            if app_menu_item.is_null() {
                return;
            }

            let target = MenuTarget::new(mtm);
            let target_ptr: *const AnyObject = Retained::into_raw(target).cast();

            let app_title = NSString::from_str("Luna Commander");
            let _: () = msg_send![app_menu_item, setTitle: &*app_title];

            let submenu_alloc: *mut AnyObject = msg_send![class!(NSMenu), alloc];
            let submenu: *mut AnyObject = msg_send![submenu_alloc, initWithTitle: &*app_title];

            let about_item = make_menu_item(
                "关于 Luna Commander",
                Some(sel!(openAbout:)),
                "",
                Some(target_ptr),
                None,
            );
            let _: () = msg_send![submenu, addItem: about_item];

            let update_item = make_menu_item(
                "检查更新...",
                Some(sel!(checkUpdates:)),
                "",
                Some(target_ptr),
                None,
            );
            let _: () = msg_send![submenu, addItem: update_item];

            let sep1: *mut AnyObject = msg_send![class!(NSMenuItem), separatorItem];
            let _: () = msg_send![submenu, addItem: sep1];

            let hide_item = make_menu_item(
                "隐藏 Luna Commander",
                Some(sel!(hide:)),
                "h",
                None,
                None,
            );
            let _: () = msg_send![submenu, addItem: hide_item];

            let hide_others_item = make_menu_item(
                "隐藏其他应用",
                Some(sel!(hideOtherApplications:)),
                "h",
                None,
                Some(CMD_MASK | OPT_MASK),
            );
            let _: () = msg_send![submenu, addItem: hide_others_item];

            let show_all_item = make_menu_item(
                "全部显示",
                Some(sel!(unhideAllApplications:)),
                "",
                None,
                None,
            );
            let _: () = msg_send![submenu, addItem: show_all_item];

            let sep2: *mut AnyObject = msg_send![class!(NSMenuItem), separatorItem];
            let _: () = msg_send![submenu, addItem: sep2];

            let quit_item = make_menu_item(
                "退出 Luna Commander",
                Some(sel!(terminate:)),
                "q",
                None,
                None,
            );
            let _: () = msg_send![submenu, addItem: quit_item];

            let _: () = msg_send![app_menu_item, setSubmenu: submenu];
        }
    }

    pub fn set_process_display_name() {
        unsafe {
            let name = NSString::from_str("Luna Commander");
            let process_info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
            if !process_info.is_null() {
                let _: () = msg_send![process_info, setProcessName: &*name];
            }
            let main_bundle: *mut AnyObject = msg_send![class!(NSBundle), mainBundle];
            if !main_bundle.is_null() {
                let info_dict: *mut AnyObject = msg_send![main_bundle, infoDictionary];
                if !info_dict.is_null() {
                    let can_set: bool =
                        msg_send![info_dict, respondsToSelector: sel!(setObject:forKey:)];
                    if can_set {
                        let k_name = NSString::from_str("CFBundleName");
                        let k_display = NSString::from_str("CFBundleDisplayName");
                        let _: () = msg_send![info_dict, setObject: &*name, forKey: &*k_name];
                        let _: () = msg_send![info_dict, setObject: &*name, forKey: &*k_display];
                    }
                }
            }
        }
    }

    pub fn take_open_about() -> bool {
        OPEN_ABOUT_FLAG.swap(false, Ordering::AcqRel)
    }

    pub fn take_check_updates() -> bool {
        CHECK_UPDATES_FLAG.swap(false, Ordering::AcqRel)
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn install_once(_ctx: &egui::Context) {}
    pub fn set_process_display_name() {}
    pub fn take_open_about() -> bool {
        false
    }
    pub fn take_check_updates() -> bool {
        false
    }
}

pub use imp::{install_once, set_process_display_name, take_check_updates, take_open_about};
