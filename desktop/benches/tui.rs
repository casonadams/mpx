//! Compare the two local rendering paths, including their in-memory destinations.
//! No live terminal, server, network, or desktop window is needed.
use mpx::rex::{tui::App as Mpx, workspace::Board};
use mpx::vt::VtScreen;
use nsh_base::{Terminal, TerminalApi, TerminalEvent};
use nsh_core::prelude::*;
use nsh_platform_tui::{AppOptions, AppView, Root};
use ratatui_core::{backend::TestBackend, terminal::Terminal as Host};
use serde_json::json;
use std::fmt::Write;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

#[path = "../src/emulator.rs"]
mod emulator;

const WIDTH: u16 = 120;
const HEIGHT: u16 = 36;
const LIMIT: Duration = Duration::from_secs(2);
static INPUT: Mutex<Option<tokio::sync::mpsc::Receiver<Vec<u8>>>> = Mutex::new(None);
static SIZE: Mutex<(u32, u32)> = Mutex::new((0, 0));

#[component]
fn Shell() -> impl IntoElement {
    provide_context(emulator::factory(Default::default()));
    let reference = component_ref::<Terminal>();
    let mut input = INPUT.lock().unwrap().take().unwrap();
    spawn(async move {
        while let Some(bytes) = input.recv().await {
            reference.api::<TerminalApi>().unwrap().write_bytes(&bytes);
        }
    });
    view().flex_1().child(
        nsh_base::terminal()
            .component_ref(&reference)
            .flex_1()
            .min_h(px(0.))
            .scrollback(emulator::SCROLLBACK)
            .font_size(px(13.))
            .line_height(px(16.))
            .on_resize(|e: &TerminalEvent| {
                if let TerminalEvent::Resize(c, r) = e {
                    *SIZE.lock().unwrap() = (*c, *r)
                }
            }),
    )
}

fn measure(label: &str, rows: u16, mut display: impl FnMut(Vec<u8>, &str, u16) -> Instant) {
    for n in [1, rows] {
        let mut times = Vec::new();
        for i in 0..250 {
            let marker = format!("frame{i:06}");
            let mut data = String::new();
            for y in 1..=n {
                write!(data,"\x1b[{y};1H\x1b[32;1m{marker}\x1b[0m  status ā b 漢字  \x1b[35mterminal foreground {y:03} {i:06}\x1b[0m  end").unwrap();
            }
            let start = Instant::now();
            let shown = display(data.into_bytes(), &marker, n);
            if i >= 10 {
                times.push(shown.duration_since(start));
            }
        }
        times.sort_unstable();
        println!(
            "{label:4} {n:2} rows   median {:>9.2?}   p95 {:>9.2?}",
            (times[119] + times[120]) / 2,
            times[227]
        );
    }
}

fn direct(cols: u16, rows: u16) {
    // Leave one additional row for the status bar outside the pane.
    let mut app = Mpx::new(&Default::default(), Default::default(), (cols, rows + 1)).unwrap();
    let view = json!({"client_id":"c","server_status":{"instance_id":"i","host_id":"h"},
        "attach_all":{"sessions":[{"session_id":"s","label":"dev"}]},
        "selected_session":{"view":{"session_id":"s","active_window_id":"w","revision":1,
        "windows":[{"window_id":"w","label":"shell","focused_block_id":"b",
        "layers":[{"layout":{"rect":[0,0,1,1],"block_id":"b"},"blocks":[{"block_id":"b","label":"app"}]}]}]}}});
    app.view("Local", Board::bootstrap(&view, None).unwrap(), true);
    let mut host = VtScreen::live(cols.into(), (rows + 1).into());
    measure("mpx", rows, |data, marker, n| {
        app.feed("b", &data);
        host.feed(&app.frame().unwrap());
        let shown = Instant::now();
        for row in 0..usize::from(n) {
            assert!(host.grid().line_text(row).unwrap().starts_with(marker));
        }
        shown
    });
}

fn main() {
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    *INPUT.lock().unwrap() = Some(rx);
    let (notify, wake) = mpsc::sync_channel(1);
    let mut options = AppOptions::default();
    options.wake = Some(Arc::new(move || {
        let _ = notify.try_send(());
    }));
    options.cache = nsh_engine::CacheOptions::off();
    let mut tty = Host::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
    let mut view = AppView::new(options);
    view.load(Root::of::<Shell>()).unwrap();
    let draw = |view: &mut AppView, tty: &mut Host<TestBackend>| {
        tty.draw(|frame| view.render(frame, frame.area())).unwrap();
    };
    let wait = |view: &AppView| {
        let max = Duration::from_millis(25);
        let timeout = view.next_frame_deadline().map_or(max, |d| {
            d.saturating_duration_since(Instant::now()).min(max)
        });
        let _ = wake.recv_timeout(timeout);
    };
    let begin = Instant::now();
    draw(&mut view, &mut tty);
    while SIZE.lock().unwrap().0 == 0 {
        assert!(begin.elapsed() < LIMIT, "NSH terminal did not mount");
        wait(&view);
        draw(&mut view, &mut tty);
    }
    let (cols, rows) = *SIZE.lock().unwrap();
    println!("Terminal pane {cols}×{rows}, 240 measured frames after 10 warmups");
    assert!(rows <= u32::from(HEIGHT));
    measure("NSH", rows as u16, |data, marker, n| {
        let start = Instant::now();
        tx.try_send(data).unwrap();
        loop {
            assert!(start.elapsed() < LIMIT, "NSH missed an update");
            wait(&view);
            draw(&mut view, &mut tty);
            let shown = Instant::now();
            let mut updated = tty
                .backend()
                .buffer()
                .content
                .chunks_exact(WIDTH.into())
                .take(n.into());
            if updated.all(|line| {
                line.iter()
                    .take(marker.len())
                    .map(|c| c.symbol())
                    .collect::<String>()
                    == marker
            }) {
                break shown;
            }
        }
    });
    direct(cols as u16, rows as u16);
}
