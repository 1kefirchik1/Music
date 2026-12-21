//! Глобальные сочетания клавиш для Windows.

use std::sync::mpsc::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use eframe::egui;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_DOWN, VK_LEFT, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_QUIT};
use ym_player::{Command, PlayerHandle};
use ym_ui::WindowCommand;

/// Ctrl+Alt+Пробел, ←, →, ↑, ↓ и N.
const KEYS: [(i32, u32); 6] = [
    (1, VK_SPACE as u32),
    (2, VK_RIGHT as u32),
    (3, VK_LEFT as u32),
    (4, VK_UP as u32),
    (5, VK_DOWN as u32),
    (6, b'N' as u32),
];

/// Поток с циклом сообщений Windows: клавиши ловятся, даже когда окно свёрнуто.
pub struct Hotkeys {
    /// Сбрасывается при выключении: даже если поток задержится, сочетания уже не сработают.
    enabled: Arc<AtomicBool>,
    thread_id: u32,
    handle: Option<JoinHandle<()>>,
}

impl Hotkeys {
    pub fn start(player: PlayerHandle, window: Sender<WindowCommand>, ctx: egui::Context) -> Option<Self> {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<u32>();
        let enabled = Arc::new(AtomicBool::new(true));
        let flag = enabled.clone();
        let handle = std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || {
                // SAFETY: обычные вызовы Win32 из собственного потока; сообщения читаются только им.
                unsafe {
                    let mut taken = 0;
                    for (id, key) in KEYS {
                        if RegisterHotKey(std::ptr::null_mut(), id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key) != 0 {
                            taken += 1;
                        } else {
                            tracing::warn!("сочетание клавиш {id} занято другой программой");
                        }
                    }
                    let _ = ready_tx.send(GetCurrentThreadId());
                    if taken == 0 {
                        return;
                    }
                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        if msg.message != WM_HOTKEY || !flag.load(Ordering::SeqCst) {
                            continue;
                        }
                        match msg.wParam as i32 {
                            1 => player.send(Command::Toggle),
                            2 => player.send(Command::Next),
                            3 => player.send(Command::Previous),
                            4 => volume(&player, 0.05),
                            5 => volume(&player, -0.05),
                            6 => {
                                let _ = window.send(WindowCommand::Toggle);
                            }
                            _ => {}
                        }
                        ctx.request_repaint();
                    }
                    for (id, _) in KEYS {
                        UnregisterHotKey(std::ptr::null_mut(), id);
                    }
                }
            })
            .ok()?;
        let thread_id = ready_rx.recv_timeout(std::time::Duration::from_secs(2)).ok()?;
        Some(Self { enabled, thread_id, handle: Some(handle) })
    }
}

fn volume(player: &PlayerHandle, delta: f32) {
    let current = player.state().volume;
    player.send(Command::SetVolume((current + delta).clamp(0.0, 1.0)));
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.enabled.store(false, Ordering::SeqCst);
        // SAFETY: сообщение отправляется потоку, который мы сами создали. Если очередь потока ещё
        // не создана, отправка не удаётся, поэтому пробуем несколько раз.
        for _ in 0..50 {
            let sent = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
            if sent != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
