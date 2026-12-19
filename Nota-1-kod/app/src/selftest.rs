//! Самопроверка окна для отладочной сборки (`NOTA_SELFTEST=1`). Изображает трей:
//! по сценарию «нажимает крестик», показывает и прячет окно и в конце просит выйти.
//! Так проверяется путь «окно скрыто, а программа живёт» без настоящего Windows.

use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use eframe::egui;
use ym_ui::{PlatformHooks, WindowCommand};

struct Scripted {
    commands: Receiver<WindowCommand>,
}

impl PlatformHooks for Scripted {
    fn has_tray(&self) -> bool {
        true
    }

    fn poll(&mut self) -> Vec<WindowCommand> {
        self.commands.try_iter().collect()
    }
}

pub fn hooks(ctx: &egui::Context) -> Option<Box<dyn PlatformHooks>> {
    std::env::var_os("NOTA_SELFTEST")?;
    let (tx, commands) = mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let wait = |secs: u64, what: &str| {
            std::thread::sleep(Duration::from_secs(secs));
            tracing::info!("selftest: {what}");
        };
        let send = |command: WindowCommand| {
            let _ = tx.send(command);
            ctx.request_repaint();
        };
        wait(5, "крестик окна, ждём скрытия в трей");
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        wait(3, "трей: переключить (окно должно показаться)");
        send(WindowCommand::Toggle);
        wait(3, "трей: переключить (окно должно спрятаться)");
        send(WindowCommand::Toggle);
        wait(3, "трей: показать");
        send(WindowCommand::Show);
        wait(3, "трей: выход");
        send(WindowCommand::Quit);
    });
    Some(Box::new(Scripted { commands }))
}
