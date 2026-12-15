// oetd: device state on /run/oetd.sock. `oetd ctl` is the client (stdin lines -> socket -> stdout);
// `oetd stream …` the client of a binary stream; `oetd mcp` the MCP server oetd runs (mcp.rs).
// Called as `nc` (the RAM image links /bin/nc here), `nc -U <path>` is the same client; any other
// `nc` use goes to BusyBox, whose nc has no -U.

mod api;
mod apps;
mod backend;
mod data;
mod editor;
mod ffi;
mod font;
mod http;
mod layout;
mod sans;
mod mcp;
mod service;
mod ssh;
mod state;
mod stream;
mod tls;
mod ui;
mod update;
mod wifi;

mod spec {
    include!(concat!(env!("OUT_DIR"), "/spec.rs"));
}

use std::{
    env, io,
    os::unix::process::CommandExt,
    os::unix::net::{UnixListener, UnixStream},
    process::exit,
    sync::{atomic::{AtomicBool, Ordering}, Arc},
    thread,
};

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn _exit(code: i32) -> !;
    fn setpgid(pid: i32, pgid: i32) -> i32;
    fn getpid() -> i32;
}
// SIGABRT/SEGV/BUS: dying with VI running panics the kernel when the next oetd inits MPP again.
// So stop the camera first, then _exit(134) = stopped, safe to restart; _exit(135) = MPP lock busy,
// do not restart. SIGTERM stays the clean path.
// oetd leads its own process group, so the children (httpd, dropbear, `oetd mcp`, services) die with it
// and the restart can bind :80/:8080/:22 again. The group kill also reaches oetd: on_signal only sets
// STOP and the watcher sleeps 100 ms, so _exit wins. Apps have their own group: apps::shutdown.
extern "C" fn on_fatal(_: i32) {
    let ok = backend::camera::shutdown_abort();
    ffi::kill(-unsafe { getpid() }, 15);
    apps::shutdown();
    println!("{}", if ok { "OETD abort: camera stopped" } else { "OETD abort: camera lock busy, not stopped" });
    unsafe { _exit(if ok { 134 } else { 135 }) }
}
extern "C" fn on_signal(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

fn sock() -> String {
    env::var("OETD_SOCK").unwrap_or_else(|_| "/run/oetd.sock".into())
}

fn ctl(path: &str) -> io::Result<()> {
    let s = UnixStream::connect(path)?;
    let mut w = s.try_clone()?;
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin(), &mut w);
        let _ = w.shutdown(std::net::Shutdown::Write);
    });
    io::copy(&mut &s, &mut io::stdout())?;
    Ok(())
}

/// `oetd stream <request>`: like ctl, but the `{"ok":true}` line is dropped so stdout carries only
/// the stream (go2rtc `exec:`, a SIP client's audio pipe). A refusal goes to stderr, exit 1.
fn stream(path: &str, req: &str) -> io::Result<bool> {
    use std::io::{BufRead, Read, Write};
    let s = UnixStream::connect(path)?;
    writeln!(&s, "stream {req}")?;
    let mut r = io::BufReader::new(s.try_clone()?);
    let mut head = String::new();
    r.read_line(&mut head)?;
    if head.trim() != "{\"ok\":true}" {
        eprint!("{head}");
        return Ok(false);
    }
    // Only `pcm play|duplex` reads the client's bytes; any other stream would get stdin it never reads, and
    // closing with unread data resets the connection under the client (a script's own text, for one).
    if req.starts_with("pcm") {
        let mut w = s.try_clone()?;
        thread::spawn(move || {
            let _ = io::copy(&mut io::stdin(), &mut w);
            let _ = w.shutdown(std::net::Shutdown::Write);
        });
    }
    let (mut out, mut buf) = (io::stdout().lock(), vec![0u8; 64 << 10]);
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(true);
        }
        out.write_all(&buf[..n])?;
        out.flush()?; // stdout is line-buffered; a stream has no lines
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args[0].rsplit('/').next() == Some("nc") {
        match &args[1..] {
            [u, path] if u == "-U" => {
                if let Err(e) = ctl(path) {
                    eprintln!("nc: {path}: {e}");
                    exit(1);
                }
                return;
            }
            rest => {
                let e = std::process::Command::new("/bin/busybox").arg("nc").args(rest).exec();
                eprintln!("nc: /bin/busybox: {e}");
                exit(1);
            }
        }
    }
    if args.get(1).map(String::as_str) == Some("stream") {
        match stream(&sock(), &args[2..].join(" ")) {
            Ok(true) => return,
            Ok(false) => exit(1),
            Err(e) => {
                eprintln!("oetd stream: {}: {e}", sock());
                exit(1);
            }
        }
    }
    if args.get(1).map(String::as_str) == Some("mcp") {
        if let Err(e) = mcp::serve() {
            eprintln!("oetd mcp: {e}");
            exit(1);
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("ctl") {
        if let Err(e) = ctl(&sock()) {
            eprintln!("oetd ctl: {}: {e}", sock());
            exit(1);
        }
        return;
    }
    if let Some(id) = spec::SPEC.iter().map(|s| s.0).find(|id| !backend::has(id)) {
        eprintln!("oetd: spec lists {id} but there is no backend for it");
        exit(1);
    }
    unsafe { setpgid(0, 0) };
    let _ = std::fs::remove_file(sock());
    let l = UnixListener::bind(sock()).unwrap_or_else(|e| {
        eprintln!("oetd: bind {}: {e}", sock());
        exit(1)
    });
    let st = Arc::new(state::State::default());
    unsafe {
        signal(2, on_signal); // SIGINT
        signal(15, on_signal); // SIGTERM
        for sig in [6, 7, 11] {
            signal(sig, on_fatal);
        }
    }
    thread::spawn(|| {
        while !STOP.load(Ordering::SeqCst) {
            thread::sleep(std::time::Duration::from_millis(100));
        }
        service::shutdown();
        apps::shutdown();
        stream::shutdown(); // a PCM stream holds MPP, which the camera needs to stop
        backend::camera::shutdown();
        ffi::kill(-unsafe { getpid() }, 15); // httpd, dropbear, `oetd mcp`: else a restart cannot bind :80
        exit(0);
    });
    data::mount();
    let (ui, src) = layout::load(data::DIR);
    layout::show(ui, src, true);
    ssh::boot(&st);
    wifi::boot(&st);
    editor::boot(&st);
    mcp::boot(&st);
    backend::spawn_all(&st);
    service::boot();
    apps::boot(&st);
    update::boot(&st);
    println!("OETD ready");
    api::serve(l, st);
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
