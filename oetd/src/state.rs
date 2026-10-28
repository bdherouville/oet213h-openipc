// Shared state: id -> JSON text. Every change is printed as serial evidence and fanned out.
use std::{
    collections::BTreeMap,
    sync::{mpsc, Mutex},
    time::Instant,
};

#[derive(Default)]
struct Inner {
    map: BTreeMap<String, (String, Instant)>,
    tiles: BTreeMap<String, String>,
    subs: Vec<mpsc::Sender<(String, String)>>,
}

#[derive(Default)]
pub struct State(Mutex<Inner>);

impl State {
    pub fn get(&self, id: &str) -> Option<String> {
        self.0.lock().unwrap().map.get(id).map(|v| v.0.clone())
    }

    /// Time of the last change, for the tile highlight.
    pub fn changed_at(&self, id: &str) -> Option<Instant> {
        self.0.lock().unwrap().map.get(id).map(|v| v.1)
    }

    /// Stores `json` (already valid JSON); a no-op when unchanged.
    pub fn set(&self, id: &str, json: &str) {
        let mut g = self.0.lock().unwrap();
        if g.map.get(id).is_some_and(|v| v.0 == json) {
            return;
        }
        g.map.insert(id.into(), (json.into(), Instant::now()));
        println!("OETD {id} {json}");
        g.subs.retain(|s| s.send((id.into(), json.into())).is_ok());
        drop(g);
        if id != "drawn" {
            crate::backend::display::wake(); // `drawn` comes from the draw loop itself: no redraw for it
        }
    }

    /// What the screen tile of `id` shows: up to two lines of 12 characters.
    pub fn set_tile(&self, id: &str, text: &str) {
        self.0.lock().unwrap().tiles.insert(id.into(), text.into());
        crate::backend::display::wake();
    }

    pub fn tile(&self, id: &str) -> String {
        self.0.lock().unwrap().tiles.get(id).cloned().unwrap_or_else(|| "-".into())
    }

    pub fn subscribe(&self) -> mpsc::Receiver<(String, String)> {
        let (tx, rx) = mpsc::channel();
        self.0.lock().unwrap().subs.push(tx);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_notifies_once() {
        let s = State::default();
        let rx = s.subscribe();
        s.set("a", "1");
        s.set("a", "1");
        s.set("a", "2");
        assert_eq!(rx.try_recv().unwrap(), ("a".into(), "1".into()));
        assert_eq!(rx.try_recv().unwrap(), ("a".into(), "2".into()));
        assert!(rx.try_recv().is_err());
        assert_eq!(s.get("a").as_deref(), Some("2"));
    }
}
