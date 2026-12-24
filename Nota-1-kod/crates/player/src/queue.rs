//! Очередь воспроизведения. `order` — порядок проигрывания индексов `items`.

use ym_api::Track;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn cycle(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Default)]
pub struct Queue {
    items: Vec<Track>,
    order: Vec<usize>,
    position: usize,
    shuffle: bool,
    pub repeat: Repeat,
}

impl Queue {
    /// Заменяет очередь и встаёт на трек `start`.
    pub fn set(&mut self, items: Vec<Track>, start: usize) {
        let start = start.min(items.len().saturating_sub(1));
        self.items = items;
        self.order = (0..self.items.len()).collect();
        self.position = start;
        if self.shuffle {
            self.shuffle_from(start);
        }
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        let Some(&current) = self.order.get(self.position) else {
            return;
        };
        if on {
            self.shuffle_from(current);
        } else {
            self.order.sort_unstable();
            self.position = self.order.iter().position(|&i| i == current).unwrap_or(0);
        }
    }

    /// Текущий трек вперёд, остальные в случайном порядке.
    fn shuffle_from(&mut self, current: usize) {
        if self.items.is_empty() {
            return;
        }
        let mut rest: Vec<usize> = (0..self.items.len()).filter(|&i| i != current).collect();
        fastrand::shuffle(&mut rest);
        self.order = std::iter::once(current).chain(rest).collect();
        self.position = 0;
    }

    pub fn current(&self) -> Option<&Track> {
        self.order.get(self.position).map(|&i| &self.items[i])
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Треки в порядке проигрывания.
    pub fn ordered(&self) -> Vec<Track> {
        self.order.iter().map(|&i| self.items[i].clone()).collect()
    }

    /// Следующий трек. `auto` — текущий доиграл сам (тогда действует повтор одного).
    /// `false`, если играть дальше нечего.
    pub fn advance(&mut self, auto: bool) -> bool {
        if self.order.is_empty() {
            return false;
        }
        if auto && self.repeat == Repeat::One {
            return true;
        }
        if self.position + 1 < self.order.len() {
            self.position += 1;
            true
        } else if self.repeat != Repeat::Off {
            self.position = 0;
            true
        } else {
            false
        }
    }

    /// Предыдущий трек; `false`, если это начало очереди.
    pub fn back(&mut self) -> bool {
        if self.position > 0 {
            self.position -= 1;
            true
        } else if self.repeat == Repeat::All && !self.order.is_empty() {
            self.position = self.order.len() - 1;
            true
        } else {
            false
        }
    }

    pub fn jump(&mut self, position: usize) -> bool {
        let ok = position < self.order.len();
        if ok {
            self.position = position;
        }
        ok
    }

    pub fn add_next(&mut self, track: Track) {
        let at = if self.order.is_empty() { 0 } else { self.position + 1 };
        self.items.push(track);
        self.order.insert(at, self.items.len() - 1);
    }

    pub fn add_last(&mut self, track: Track) {
        self.items.push(track);
        self.order.push(self.items.len() - 1);
    }

    /// Убирает трек из очереди; играющий не трогает.
    pub fn remove(&mut self, position: usize) {
        if position >= self.order.len() || position == self.position {
            return;
        }
        let item = self.order.remove(position);
        self.items.remove(item);
        for index in &mut self.order {
            if *index > item {
                *index -= 1;
            }
        }
        if position < self.position {
            self.position -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(n: usize) -> Vec<Track> {
        (0..n)
            .map(|i| Track {
                id: i.to_string(),
                title: format!("T{i}"),
                version: None,
                artists: vec![],
                album: None,
                duration_ms: 1000,
                cover: None,
                available: true,
                explicit: false,
                released: None,
            })
            .collect()
    }

    fn id(q: &Queue) -> &str {
        &q.current().unwrap().id
    }

    #[test]
    fn walks_and_repeats() {
        let mut q = Queue::default();
        q.set(tracks(3), 1);
        assert_eq!(id(&q), "1");
        assert!(q.advance(true));
        assert_eq!(id(&q), "2");
        assert!(!q.advance(true));
        q.repeat = Repeat::All;
        assert!(q.advance(true));
        assert_eq!(id(&q), "0");
        assert!(q.back());
        assert_eq!(id(&q), "2");
        q.repeat = Repeat::One;
        assert!(q.advance(true));
        assert_eq!(id(&q), "2");
        assert!(q.advance(false));
        assert_eq!(id(&q), "0");
    }

    #[test]
    fn shuffle_keeps_current_and_restores_order() {
        let mut q = Queue::default();
        q.set(tracks(50), 7);
        q.set_shuffle(true);
        assert_eq!((id(&q), q.position()), ("7", 0));
        let mut ids: Vec<usize> = q.ordered().iter().map(|t| t.id.parse().unwrap()).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..50).collect::<Vec<_>>());
        q.advance(false);
        let current = id(&q).to_owned();
        q.set_shuffle(false);
        assert_eq!(id(&q), current);
        assert_eq!(q.position(), current.parse::<usize>().unwrap());
    }

    #[test]
    fn edits() {
        let mut q = Queue::default();
        q.set(tracks(3), 1);
        q.add_next(tracks(10).remove(9));
        q.add_last(tracks(9).remove(8));
        let order = |q: &Queue| q.ordered().iter().map(|t| t.id.clone()).collect::<String>();
        assert_eq!(order(&q), "01928");
        q.remove(0);
        assert_eq!((order(&q).as_str(), id(&q)), ("1928", "1"));
        q.remove(0);
        assert_eq!(id(&q), "1");
        q.remove(2);
        assert_eq!(order(&q), "198");
    }

    #[test]
    fn empty_queue_is_safe() {
        let mut q = Queue::default();
        q.set(vec![], 5);
        q.set_shuffle(true);
        assert!(q.current().is_none() && !q.advance(true) && !q.back() && !q.jump(0));
    }
}
