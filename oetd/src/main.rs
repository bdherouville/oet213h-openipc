// oetd: device state on /run/oetd.sock. `oetd ctl` is the client (stdin lines -> socket -> stdout).
#![allow(dead_code)] // backends and the painter are wired in as they land

mod api;
mod backend;
mod state;
mod ui;

mod spec {
    include!(concat!(env!("OUT_DIR"), "/spec.rs"));
}

use std::{
    env, io,
    os::unix::net::{UnixListener, UnixStream},
    process::exit,
    sync::Arc,
    thread,
};

fn sock() -> String {
    env::var("OETD_SOCK").unwrap_or_else(|_| "/run/oetd.sock".into())
}

fn ctl() -> io::Result<()> {
    let s = UnixStream::connect(sock())?;
    let mut w = s.try_clone()?;
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin(), &mut w);
        let _ = w.shutdown(std::net::Shutdown::Write);
    });
    io::copy(&mut &s, &mut io::stdout())?;
    Ok(())
}

fn main() {
    if env::args().nth(1).as_deref() == Some("ctl") {
        if let Err(e) = ctl() {
            eprintln!("oetd ctl: {}: {e}", sock());
            exit(1);
        }
        return;
    }
    if let Some(id) = spec::SPEC.iter().map(|s| s.0).find(|id| !backend::has(id)) {
        eprintln!("oetd: spec lists {id} but there is no backend for it");
        exit(1);
    }
    let _ = std::fs::remove_file(sock());
    let l = UnixListener::bind(sock()).unwrap_or_else(|e| {
        eprintln!("oetd: bind {}: {e}", sock());
        exit(1)
    });
    println!("OETD ready");
    api::serve(l, Arc::new(state::State::default()));
}

#[cfg(test)]
mod tests {
    #[test]
    fn spec_ids_are_the_enabled_rows_of_index() {
        let idx = std::fs::read_to_string(env!("OETD_SPEC_PATH")).unwrap();
        let want: Vec<&str> = idx
            .lines()
            .filter(|l| l.contains("| enabled |"))
            .map(|l| l.split('|').nth(7).unwrap().trim().trim_matches('`'))
            .collect();
        let got: Vec<&str> = crate::spec::SPEC.iter().map(|s| s.0).collect();
        assert_eq!(got, want);
        assert_eq!(got.len(), 15);
    }
}
