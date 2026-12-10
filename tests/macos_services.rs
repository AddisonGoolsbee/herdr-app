#[cfg(target_os = "macos")]
fn main() {
    use gpui::*;
    use objc2::{ClassType, MainThreadMarker, MainThreadOnly, rc::Retained, runtime::{AnyObject, Imp, Sel}, sel};
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags as Flags, NSEventType, NSMenu, NSMenuItem, NSView};
    use objc2_foundation::{NSMutableArray, NSPoint, NSString, ns_string};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{cell::{Cell, RefCell}, rc::Rc};

    actions!(service_test, [LocalShortcut]);
    struct Sink(FocusHandle, Rc<RefCell<Vec<String>>>);
    impl Render for Sink {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let keys = self.1.clone();
            div().track_focus(&self.0).on_key_down(move |event, _, cx| {
                keys.borrow_mut().push(event.keystroke.key.clone());
                cx.stop_propagation();
            })
        }
    }

    thread_local! { static MENU: RefCell<Option<Retained<NSMenu>>> = const { RefCell::new(None) }; }
    extern "C-unwind" fn private_menu(_: &AnyObject, _: Sel) -> *const NSMenu {
        MENU.with_borrow(|menu| menu.as_ref().map_or(std::ptr::null(), Retained::as_ptr))
    }

    gpui_platform::application().with_activation_policy(ActivationPolicy::Prohibited).run(|cx| {
        let mtm = MainThreadMarker::new().unwrap();
        cx.set_menus(vec![Menu::new("Test").items([MenuItem::os_submenu("Services", SystemMenuType::Services)])]);
        let native = NSApplication::sharedApplication(mtm);
        let services_item = native.mainMenu().unwrap().itemAtIndex(0).unwrap().submenu().unwrap().itemWithTitle(ns_string!("Services")).unwrap();
        assert_eq!(Retained::as_ptr(&native.servicesMenu().unwrap()), Retained::as_ptr(&services_item.submenu().unwrap()));
        let services = NSMenu::new(mtm);
        services.setAutoenablesItems(false);
        let received = NSMutableArray::<NSMenuItem>::new();
        let item = unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), ns_string!("Test service"), Some(sel!(addObject:)), ns_string!("n"));
            item.setTarget(Some(&received));
            item
        };
        let hyper = Flags::Control | Flags::Option | Flags::Shift | Flags::Command;
        item.setKeyEquivalentModifierMask(hyper);
        services.addItem(&item);

        let local = Rc::new(Cell::new(0));
        let fired = local.clone();
        cx.bind_keys([KeyBinding::new("cmd-ctrl-alt-shift-t", LocalShortcut, None)]);
        cx.on_action(move |_: &LocalShortcut, _| fired.set(fired.get() + 1));
        let keys = Rc::new(RefCell::new(Vec::new()));
        let handle = cx.open_window(WindowOptions { show: false, focus: false, ..Default::default() }, |window, cx| cx.new(|cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            Sink(focus, keys.clone())
        })).unwrap();
        let view = cx.update_window(handle.into(), |_, window, cx| {
            let _ = window.draw(cx);
            let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).unwrap().as_raw() else { unreachable!() };
            unsafe { Retained::<NSView>::retain(handle.ns_view.cast().as_ptr()).unwrap() }
        }).unwrap();

        let app = cx.to_async();
        cx.foreground_executor().spawn(async move {
            // AppKit repopulates its Services menu with the user's real shortcuts.
            MENU.set(Some(services.clone()));
            let method = NSApplication::class().instance_method(sel!(servicesMenu)).unwrap();
            let original = unsafe { method.set_implementation(std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel) -> *const NSMenu, Imp>(private_menu)) };
            assert_eq!(Retained::as_ptr(&native.servicesMenu().unwrap()), Retained::as_ptr(&services));
            let press = |control_char: &str, letter: &str, code, timestamp, flags| {
                NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    NSEventType::KeyDown, NSPoint::new(0., 0.), flags, timestamp, view.window().unwrap().windowNumber(), None,
                    &NSString::from_str(control_char), &NSString::from_str(letter), false, code,
                ).unwrap()
            };
            let n = press("\x0e", "N", 45, 1., hyper);
            assert!(view.performKeyEquivalent(&n));
            view.keyDown(&n);
            assert_eq!(received.count(), 1);
            assert!(keys.borrow().is_empty());
            let window = view.window().unwrap();
            assert!(window.makeFirstResponder(Some(&view)));
            window.sendEvent(&press("\x0e", "N", 45, 2., hyper));
            assert_eq!(received.count(), 2);
            assert!(keys.borrow().is_empty());
            assert!(view.performKeyEquivalent(&press("\x14", "T", 17, 3., hyper)));
            assert_eq!(local.get(), 1);
            assert!(keys.borrow().is_empty());
            view.keyDown(&press("\x0e", "n", 45, 4., hyper ^ Flags::Shift));
            assert_eq!(received.count(), 2);
            assert_eq!(keys.borrow().as_slice(), ["n"]);
            item.setEnabled(false);
            assert!(view.performKeyEquivalent(&press("\x0e", "N", 45, 5., hyper)));
            assert_eq!(received.count(), 2);
            services.removeItem(&item);
            assert!(view.performKeyEquivalent(&press("\x0e", "N", 45, 6., hyper)));
            assert_eq!(keys.borrow().as_slice(), ["n", "n", "n"]);
            assert_eq!(received.count(), 2);
            unsafe { method.set_implementation(original) };
            app.update(|cx| cx.quit());
        }).detach();
    });
}

#[cfg(not(target_os = "macos"))]
fn main() {}
