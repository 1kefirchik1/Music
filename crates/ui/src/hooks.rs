//! Связь окна с операционной системой: трей и медиаклавиши. Реализуется в
//! приложении, поэтому сам интерфейс не зависит от Windows.

use std::path::PathBuf;

use ym_player::PlayerState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    /// Показать окно и вынести вперёд.
    Show,
    /// Спрятать, если видно; показать, если спрятано.
    Toggle,
    /// Полностью закрыть приложение.
    Quit,
}

/// Настройки, которые нужно передать системе: глобальные сочетания клавиш.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemOptions {
    pub hotkeys: bool,
}

pub trait PlatformHooks {
    /// Включает или выключает глобальные клавиши.
    fn configure(&mut self, _options: &SystemOptions) {}

    /// Есть ли значок в трее. Без него окно нельзя прятать.
    fn has_tray(&self) -> bool {
        false
    }

    /// Сменился трек или состояние воспроизведения. Вызывается на потоке окна.
    fn player_changed(&mut self, _state: &PlayerState) {}

    /// Сменился значок приложения: обновить его в трее. Сторона квадрата — `size` пикселей.
    fn set_icon(&mut self, _rgba: Vec<u8>, _size: u32) {}

    /// Умеет ли система показать окно выбора картинки.
    fn can_pick_image(&self) -> bool {
        false
    }

    /// Показывает окно выбора картинки (не блокируя окно программы) и вызывает `done`
    /// с выбранным файлом или `None`, если выбор отменён.
    fn pick_image(&mut self, done: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
        done(None);
    }

    /// Умеет ли система показать окно выбора файла со списком треков.
    fn can_pick_file(&self) -> bool {
        false
    }

    /// Окно выбора файла со списком (.json, .csv, .txt); `done` получает путь или `None`.
    fn pick_list_file(&mut self, done: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
        done(None);
    }

    /// Команды, пришедшие от трея. Вызывается на потоке окна.
    fn poll(&mut self) -> Vec<WindowCommand> {
        Vec::new()
    }
}

/// Заглушка: ни трея, ни медиаклавиш.
pub struct NoHooks;

impl PlatformHooks for NoHooks {}
