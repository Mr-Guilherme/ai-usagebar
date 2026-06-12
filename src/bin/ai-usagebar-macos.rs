#[cfg(target_os = "macos")]
mod macos_app {
    use std::cell::RefCell;
    use std::ptr::NonNull;

    use ai_usagebar::macos::StatusSnapshot;
    use ai_usagebar::widget::cli::Cli;
    use ai_usagebar::widget::run::{run, status_output};
    use block2::RcBlock;
    use clap::Parser;
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly, sel};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSMenu, NSMenuItem, NSStatusBar,
        NSStatusItem, NSVariableStatusItemLength,
    };
    use objc2_foundation::{NSString, NSTimer};

    const REFRESH_SECONDS: u64 = 300;

    thread_local! {
        static CONTROLLER: RefCell<Option<StatusController>> = const { RefCell::new(None) };
    }

    struct StatusController {
        cli: Cli,
        runtime: tokio::runtime::Runtime,
        status_item: Retained<NSStatusItem>,
        menu: Retained<NSMenu>,
        _timer_block: RcBlock<dyn Fn(NonNull<NSTimer>)>,
        _timer: Retained<NSTimer>,
    }

    impl StatusController {
        fn install(mtm: MainThreadMarker, cli: Cli) -> Result<(), String> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("failed to create tokio runtime: {e}"))?;

            let status_bar = NSStatusBar::systemStatusBar();
            let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
            let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns_string("AI Usage"));
            menu.setAutoenablesItems(false);
            status_item.setMenu(Some(&menu));

            let block = RcBlock::new(|_timer: NonNull<NSTimer>| {
                refresh_controller();
            });
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_repeats_block(
                    REFRESH_SECONDS as f64,
                    true,
                    &block,
                )
            };

            let controller = Self {
                cli,
                runtime,
                status_item,
                menu,
                _timer_block: block,
                _timer: timer,
            };
            CONTROLLER.with(|slot| {
                *slot.borrow_mut() = Some(controller);
            });
            refresh_controller();
            Ok(())
        }

        fn refresh(&mut self) {
            let output = self.runtime.block_on(status_output(&self.cli));
            let snapshot = StatusSnapshot::from_waybar(&output);
            self.render(snapshot);
        }

        fn render(&self, snapshot: StatusSnapshot) {
            if let Some(button) = self.status_item.button(MainThreadMarker::new().unwrap()) {
                button.setTitle(&ns_string(&snapshot.title));
            }
            self.menu.removeAllItems();

            self.menu.addItem(&info_item(&snapshot.title));
            self.menu
                .addItem(&NSMenuItem::separatorItem(MainThreadMarker::new().unwrap()));
            for line in snapshot.lines {
                self.menu.addItem(&info_item(&line));
            }
            self.menu
                .addItem(&NSMenuItem::separatorItem(MainThreadMarker::new().unwrap()));
            self.menu.addItem(&quit_item());
        }
    }

    fn refresh_controller() {
        CONTROLLER.with(|slot| {
            if let Some(controller) = slot.borrow_mut().as_mut() {
                controller.refresh();
            }
        });
    }

    fn info_item(title: &str) -> Retained<NSMenuItem> {
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(MainThreadMarker::new().unwrap()),
                &ns_string(title),
                None,
                &ns_string(""),
            )
        };
        item.setEnabled(true);
        item
    }

    fn quit_item() -> Retained<NSMenuItem> {
        unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(MainThreadMarker::new().unwrap()),
                &ns_string("Quit ai-usagebar"),
                Some(sel!(terminate:)),
                &ns_string("q"),
            )
        }
    }

    fn ns_string(s: &str) -> Retained<NSString> {
        NSString::from_str(s)
    }

    pub fn main() {
        let cli = Cli::parse();
        if should_delegate_to_cli(&cli) {
            std::process::exit(run_cli_mode(cli));
        }

        let Some(mtm) = MainThreadMarker::new() else {
            eprintln!("ai-usagebar-macos must run on the main thread");
            std::process::exit(1);
        };

        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        if let Err(e) = StatusController::install(mtm, cli) {
            eprintln!("{e}");
            std::process::exit(1);
        }

        app.run();
    }

    fn should_delegate_to_cli(cli: &Cli) -> bool {
        cli.cycle_next || cli.cycle_prev || cli.watch.is_some() || cli.pretty || cli.json
    }

    fn run_cli_mode(cli: Cli) -> i32 {
        match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt.block_on(run(cli)),
            Err(e) => {
                eprintln!("failed to create tokio runtime: {e}");
                1
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn main() {
    macos_app::main();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("ai-usagebar-macos is only available on macOS");
}
