//! Render fidelity: every frame the app draws lands on the harness terminal, which keeps its state
//! across frames, and after each frame every visible pane's region must match that pane's own
//! screen. This catches stale cells when frames are drawn incrementally, including the vim-style
//! sequences that broke rendering before (scroll regions, insert/delete line, alternate screen).
use mpx::keys::KeyCode;

use mpx::config::WindowSize;
use mpx::config::{Config, WindowOptions};
use mpx::layout::Direction;
use mpx::layout::Rect;
use mpx::tui::app::{AttachOpts, ClockSource, Mode};
use mpx::tui::labels::{label, label_rect, pane_numbers};

use super::support::{ECHO, Harness, MAIN, SESSION, SIZE, open_app, screen_text, split};

/// Whether the cell at (`x`, `y`) lies inside `area`.
fn inside(area: Rect, x: u16, y: u16) -> bool {
    x >= area.x && x < area.x + area.width && y >= area.y && y < area.y + area.height
}

/// Draws a frame and asserts that every visible pane shows exactly its own screen, except the cells
/// inside `masked`, which an overlay covers on purpose. The focused (undimmed) pane must also match
/// attribute for attribute.
pub(super) async fn check_masked(h: &mut Harness, step: &str, masked: &[Rect]) {
    h.frame().await;
    for (name, rect, focused) in h.app.panes.clone() {
        let pane = h.app.vt.get(&name).expect("pane screen");
        for y in 0..rect.height as usize {
            for x in 0..rect.width as usize {
                let (tx, ty) = (rect.x + x as u16, rect.y + y as u16);
                if masked.iter().any(|area| inside(*area, tx, ty)) {
                    continue;
                }
                let want = pane.grid().get_cell(x, y).copied().unwrap_or_default();
                let got = h
                    .terminal
                    .grid()
                    .get_cell(tx as usize, ty as usize)
                    .copied()
                    .unwrap_or_default();
                assert_eq!(
                    (got.c, got.combining),
                    (want.c, want.combining),
                    "{step}: pane {name} char at ({x},{y})\nterminal:\n{}",
                    h.terminal.snapshot()
                );
                if focused {
                    assert_eq!(
                        got.style, want.style,
                        "{step}: pane {name} style at ({x},{y})"
                    );
                }
            }
        }
    }
}

/// Draws a frame and asserts that every visible pane shows exactly its own screen; the focused
/// (undimmed) pane must also match attribute for attribute.
async fn check(h: &mut Harness, step: &str) {
    check_masked(h, step, &[]).await;
}

/// Closes the overlay the caller just opened with Esc, then asserts every pane matches again.
async fn esc_overlay(h: &mut Harness, step: &str) {
    h.frame().await;
    h.key(KeyCode::Esc).await;
    check(h, step).await;
}

/// The cells the display-panes numbers cover in the last frame.
fn number_areas(h: &Harness) -> Vec<Rect> {
    let mut areas = Vec::new();
    for (number, name) in pane_numbers(&h.app.panes, &h.app.nodes) {
        let found = h.app.panes.iter().find(|(pane, ..)| *pane == name);
        let Some(&(_, area, _)) = found else { continue };
        let block = label(
            &number.to_string(),
            area.width as usize,
            area.height as usize,
        );
        areas.push(label_rect(area, &block));
    }
    areas
}

fn numbered_lines(prefix: &str, n: usize) -> String {
    (1..=n)
        .map(|i| {
            let accent = if i % 2 == 0 {
                " café → ✓ 漢字 e\u{301}"
            } else {
                ""
            };
            format!(
                "{prefix} line {i:02}{accent} \x1b[3{};1mcolored\x1b[0m \x1b[9{}mbright\x1b[0m\r\n",
                i % 8,
                i % 8
            )
        })
        .collect()
}

const VIM_LIKE: &str = concat!(
    "\x1b[?1049h\x1b[2J\x1b[H",
    "\x1b[44;3m status \x1b[0m \x1b[7m reverse fill \x1b[K\x1b[0m\r\n",
    "alpha\r\nbeta\r\ngamma\r\ndelta\r\nepsilon\r\nzeta\r\neta\r\ntheta\r\n",
    "\x1b[3;12r\x1b[12;1H",
    "\r\nscrolled-1\r\nscrolled-2\r\nscrolled-3",
    "\x1b[4;1H\x1b[2L",
    "\x1b[7;1H\x1b[3M",
    "\x1b[r\x1b[20;10H\x1b[4mpositioned\x1b[24m\x1b[20;30G\x1b[38;5;208mcha\x1b[38;2;10;20;30mrgb\x1b[0m",
    "\x1b[22;1H\x1b[KVIM-DONE"
);

/// Wide characters, a combining mark and an emoji, a row of wide characters that wraps at the pane's
/// edge, then halves of wide characters overwritten, straddled and cut by DCH.
const WIDE: &str = concat!(
    "\x1b[2J\x1b[H漢字かな \u{1f600} e\u{301}x \u{ff21}\u{ff22} \u{2764}\u{fe0f}#\u{fe0f}\u{20e3}\r\n",
    "漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字漢字!\r\n",
    "\x1b[1;2HX\x1b[1;5H字\x1b[2;1H\x1b[P\x1b[6;1H── 漢 ──",
    "\x1b[8;1HWIDE-DONE"
);

#[tokio::test]
async fn frames_keep_the_terminal_identical_to_the_panes() {
    let config = Config {
        which_key_delay_ms: 0,
        ..Config::default()
    };
    let mut h = Harness::start(config, ECHO).await;
    // The harness terminal has left/right margins, so panes beside the sidebar or a split scroll
    // through them; the drawing tests cover terminals without.
    h.app.canvas.set_lr_margins(true);
    check(&mut h, "attach").await;

    let fill = format!("{}FILL-DONE", numbered_lines("main", 40));
    h.emit(MAIN, &fill, "FILL-DONE").await;
    check(&mut h, "scrolling fill").await;

    h.emit(MAIN, VIM_LIKE, "VIM-DONE").await;
    check(&mut h, "vim-style redraw on the alternate screen").await;

    h.emit(
        MAIN,
        "\x1b[2J\x1b[Hcleared\x1b[5;5HCLEAR-DONE",
        "CLEAR-DONE",
    )
    .await;
    check(&mut h, "full clear").await;

    h.emit(MAIN, "\x1b[?1049lALT-OFF", "ALT-OFF").await;
    check(&mut h, "alternate screen left").await;

    split(&mut h.probe, MAIN, "side", Direction::Horizontal).await;
    check(&mut h, "after split").await;
    h.emit(MAIN, "\x1b[4;3HLEFT-CACHED", "LEFT-CACHED").await;
    check(&mut h, "one dirty row in the left pane").await;
    h.emit("side", "\x1b[4;3HRIGHT-CACHED", "RIGHT-CACHED")
        .await;
    check(&mut h, "the same terminal row changes in the right pane").await;
    h.emit(MAIN, "\x1b[4;3H\x1b[6PEDIT-DONE", "EDIT-DONE").await;
    check(&mut h, "a character edit preserves the neighboring pane").await;
    let side = format!("{}SIDE-DONE", numbered_lines("side", 35));
    h.emit("side", &side, "SIDE-DONE").await;
    check(&mut h, "unfocused pane scrolls").await;
    h.emit("side", WIDE, "WIDE-DONE").await;
    check(&mut h, "wide characters in a split pane").await;
    h.emit(MAIN, WIDE, "WIDE-DONE").await;
    check(&mut h, "wide characters in the focused pane").await;

    h.prefixed_char('z').await;
    check(&mut h, "zoomed").await;
    h.prefixed_char('z').await;
    check(&mut h, "unzoomed").await;

    h.prefixed_char('?').await;
    esc_overlay(&mut h, "help overlay closed").await;

    h.ctrl('b').await;
    esc_overlay(&mut h, "prefix HUD dismissed").await;

    h.key(KeyCode::Char(':')).await;
    esc_overlay(&mut h, "command prompt cancelled").await;

    h.emit(MAIN, "\x1b[H\x1b[2Jfinal\r\nFINAL-DONE", "FINAL-DONE")
        .await;
    check(&mut h, "redraw after overlays").await;

    h.prefixed_char('?').await;
    esc_overlay(&mut h, "overlay closed").await;
    h.prefixed_char('z').await;
    check(&mut h, "zoomed pane").await;
    h.prefixed_char('z').await;
    check(&mut h, "unzoomed pane").await;

    h.prefixed_char('z').await;
    let zoomed = format!("{}ZOOM-DONE", numbered_lines("zoom", 12));
    h.emit(MAIN, &zoomed, "ZOOM-DONE").await;
    check(&mut h, "zoomed pane scrolls on the terminal").await;
    h.prefixed_char('z').await;
    check(&mut h, "unzoomed after scrolling").await;

    // Zoom set on the daemon by another client: the terminal follows it, scrolling included.
    h.probe
        .zoom(None, None)
        .await
        .expect("zoom from another client");
    check(&mut h, "zoomed by another client").await;
    let scrolled = format!("{}DAEMON-ZOOM-DONE", numbered_lines("daemon", 12));
    h.emit(MAIN, &scrolled, "DAEMON-ZOOM-DONE").await;
    check(&mut h, "zoomed by another client scrolls").await;
    h.probe
        .zoom(None, Some(false))
        .await
        .expect("unzoom from another client");
    check(&mut h, "unzoomed by another client").await;

    h.probe.kill("side").await.expect("kill side");
    split(&mut h.probe, MAIN, "below", Direction::Vertical).await;
    check(&mut h, "stacked panes").await;
    let below = format!("{}BELOW-DONE", numbered_lines("below", 9));
    h.emit("below", &below, "BELOW-DONE").await;
    check(&mut h, "lower pane scrolls inside its own rows").await;
    let above = format!("{}ABOVE-DONE", numbered_lines("above", 9));
    h.emit(MAIN, &above, "ABOVE-DONE").await;
    check(&mut h, "upper pane scrolls inside its own rows").await;
    h.emit(MAIN, VIM_LIKE, "VIM-DONE").await;
    check(&mut h, "scroll regions inside a stacked pane").await;
}

#[tokio::test]
async fn pane_overlays_cover_only_their_own_cells() {
    let config = Config {
        which_key_delay_ms: 0,
        ..Config::default()
    };
    let mut h = Harness::start(config, ECHO).await;
    h.app.canvas.set_lr_margins(true);
    split(&mut h.probe, MAIN, "side", Direction::Horizontal).await;
    check(&mut h, "after split").await;
    h.emit("side", "side text", "side text").await;
    check(&mut h, "two panes").await;

    h.command("display-panes -d 0").await;
    h.frame().await;
    let numbers = number_areas(&h);
    assert_eq!(numbers.len(), 2, "one number per pane");
    check_masked(&mut h, "pane numbers shown", &numbers).await;
    h.key(KeyCode::Esc).await;
    check(&mut h, "pane numbers dismissed").await;

    h.command("clock-mode").await;
    h.app.chrome.clock = ClockSource::Fixed(9, 41);
    h.frame().await;
    let clock = h.rect_of(MAIN);
    check_masked(&mut h, "clock fills the active pane", &[clock]).await;
    h.key(KeyCode::Char('x')).await;
    check(&mut h, "clock dismissed").await;
}

#[tokio::test]
async fn two_status_lines_keep_each_pane_identical_to_its_screen() {
    let config = Config {
        which_key_delay_ms: 0,
        status_lines: 2,
        status_format: vec![String::new(), "second #{session_name}".to_string()],
        ..Config::default()
    };
    let mut h = Harness::start(config, ECHO).await;
    h.app.canvas.set_lr_margins(true);
    check(&mut h, "attach with two status lines").await;
    assert_eq!(h.app.rows.status_h, 2);
    let drawn = h.frame().await;
    let second = drawn
        .lines()
        .nth(usize::from(SIZE.1) - 1)
        .unwrap_or_default();
    assert!(second.contains("second test"), "{second:?}");

    split(&mut h.probe, MAIN, "side", Direction::Horizontal).await;
    check(&mut h, "after split above two status lines").await;
    h.emit("side", "side text", "side text").await;
    check(&mut h, "two panes above two status lines").await;
}

/// A window laid out for a smaller client than this one leaves the rest of this client's pane area
/// empty: every cell no pane covers is blank, and the panes still show their own screens.
#[tokio::test]
async fn a_window_laid_out_smaller_than_this_client_blanks_the_rest() {
    let config = Config {
        window: WindowOptions {
            window_size: WindowSize::Smallest,
            ..WindowOptions::default()
        },
        which_key_delay_ms: 0,
        ..Config::default()
    };
    let mut h = Harness::start(config, ECHO).await;
    check(&mut h, "attach").await;
    let fill = format!("{}FILL-DONE", numbered_lines("main", 40));
    h.emit(MAIN, &fill, "FILL-DONE").await;
    check(&mut h, "full window").await;

    let small_config = Config {
        window: WindowOptions {
            window_size: WindowSize::Smallest,
            ..WindowOptions::default()
        },
        which_key_delay_ms: 0,
        ..Config::default()
    };
    let (mut small, _events) = open_app(
        &h.sandbox,
        SESSION,
        small_config,
        AttachOpts::default(),
        Some("small".into()),
        SIZE,
    )
    .await;
    small.report_size(60, 20).await;
    let _ = h.app.on_tick().await;
    check(&mut h, "window smaller than this client").await;

    let (w, height) = h.app.viewport;
    let top = h.app.rows.pane_top;
    let mut blank_cells = 0;
    for y in top..top + height {
        for x in 0..w {
            if h.app.panes.iter().any(|(_, r, _)| r.contains(x, y)) {
                continue;
            }
            let cell = h.terminal.grid().get_cell(x as usize, y as usize);
            assert_eq!(cell.map(|c| c.c), Some(' '), "uncovered cell ({x},{y})");
            blank_cells += 1;
        }
    }
    assert!(blank_cells > 0, "the smaller window leaves cells uncovered");
}

#[tokio::test]
async fn links_underlines_sync_and_overlays_keep_the_terminal_identical() {
    let config = Config {
        which_key_delay_ms: 0,
        ..Config::default()
    };
    let mut h = Harness::start(config, ECHO).await;
    h.app.canvas.set_lr_margins(true);
    split(&mut h.probe, MAIN, "side", Direction::Horizontal).await;
    check(&mut h, "after split").await;

    // Hyperlinks (OSC 8), underline styles and underline colours reach the terminal as the pane
    // holds them.
    let styled = concat!(
        "\x1b]8;;https://fid.test/a\x1b\\LINK\x1b]8;;\x1b\\ ",
        "\x1b[4:3mcurly\x1b[0m \x1b[4:2mdouble\x1b[0m ",
        "\x1b[58;5;196m\x1b[4mred\x1b[0m \x1b[58;2;1;2;3m\x1b[4:5mcolour\x1b[0m STYLE-DONE",
    );
    h.emit(MAIN, styled, "STYLE-DONE").await;
    check(&mut h, "links and underline styles").await;

    // A synchronized update holds the pane's drawing: the frame keeps the last complete state
    // until the program ends the update.
    h.probe
        .send_input(MAIN, "\x1b[?2026hHELD-TEXT")
        .await
        .expect("send");
    h.until("update begun", |app| {
        app.vt.get(MAIN).is_some_and(|vt| vt.sync_output())
    })
    .await;
    let held = h.frame().await;
    assert!(
        !held.contains("HELD-TEXT"),
        "a synchronized update is held\n{held}"
    );
    h.emit(MAIN, "\x1b[?2026l SYNC-END", "SYNC-END").await;
    check(&mut h, "synchronized update ended").await;

    // A completed popup remains open without -E, so rendering does not depend on PTY input
    // translation or on when the command exits.
    h.command("display-popup -w 40 -h 10 'printf POPUP-OUT'")
        .await;
    h.until_popup("popup printed", |popup| {
        screen_text(popup).contains("POPUP-OUT")
    })
    .await;
    h.until_popup("popup exited", |popup| popup.exited).await;
    let popup = match &h.app.mode {
        Mode::Popup(popup) => popup.rect,
        _ => panic!("popup should be open"),
    };
    check_masked(&mut h, "popup overlay", &[popup]).await;
    h.key(KeyCode::Enter).await;
    assert!(h.mode_is_normal(), "popup closed");
    check(&mut h, "popup closed").await;

    // A menu covers its own box the same way.
    h.command("display-menu -x 5 -y 5 Zoom z 'resize-pane -Z'")
        .await;
    let menu = match &h.app.mode {
        Mode::Menu(menu) => menu.rect,
        _ => panic!("menu should be open"),
    };
    check_masked(&mut h, "menu overlay", &[menu]).await;
    h.key(KeyCode::Esc).await;
    check(&mut h, "menu closed").await;
}

/// A pane that grows when the pane below it closes keeps its terminal identical to its screen,
/// with its content bottom-anchored, on the main screen and on the alternate screen.
#[tokio::test]
async fn a_pane_that_grows_keeps_the_terminal_identical_to_its_screen() {
    let config = Config {
        which_key_delay_ms: 0,
        ..Config::default()
    };
    let mut h = Harness::start(config, ECHO).await;
    h.app.canvas.set_lr_margins(true);
    check(&mut h, "attach").await;

    split(&mut h.probe, MAIN, "below", Direction::Vertical).await;
    check(&mut h, "stacked panes").await;
    let fill = format!("{}PROMPT$", numbered_lines("top", 20));
    h.emit(MAIN, &fill, "PROMPT$").await;
    check(&mut h, "upper pane filled").await;
    h.probe.kill("below").await.expect("kill below");
    check(&mut h, "upper pane grows with content").await;

    split(&mut h.probe, MAIN, "below", Direction::Vertical).await;
    check(&mut h, "stacked again").await;
    h.emit(MAIN, VIM_LIKE, "VIM-DONE").await;
    check(&mut h, "alternate screen in the upper pane").await;
    h.probe.kill("below").await.expect("kill below again");
    check(&mut h, "alternate screen pane grows").await;
}

/// Unix only: ConPTY holds a synchronized update itself, so the text is not delivered during it.
#[cfg(unix)]
#[tokio::test]
async fn a_held_synchronized_update_has_a_deadline_that_ends_the_hold() {
    use mpx::tui::outer::SYNC_HOLD;
    use std::time::Instant;

    let mut h = Harness::started(ECHO).await;
    h.frame().await;
    assert!(h.app.sync_deadline().is_none(), "nothing is held");

    h.probe
        .send_input(MAIN, "\x1b[?2026hHELD-TEXT")
        .await
        .expect("send");
    h.until("update begun", |app| {
        app.vt.get(MAIN).is_some_and(|vt| vt.sync_output())
    })
    .await;
    assert!(!h.frame().await.contains("HELD-TEXT"));
    let due = h.app.sync_deadline().expect("a held pane wakes the loop");
    assert!(due <= Instant::now() + SYNC_HOLD);

    let began = Instant::now().checked_sub(SYNC_HOLD * 2).expect("clock");
    h.app.outer.sync_since.insert(MAIN.to_string(), began);
    assert!(
        h.app.sync_deadline().is_none(),
        "an expired hold does not wake the loop again"
    );
    assert!(
        h.frame().await.contains("HELD-TEXT"),
        "the expired hold draws the pane"
    );
}

#[tokio::test]
async fn screen_switches_and_terminal_modes_keep_the_terminal_identical() {
    let mut h = Harness::start(Config::default(), ECHO).await;
    check(&mut h, "attach").await;

    let fill = format!("{}FILL-DONE", numbered_lines("main", 30));
    h.emit(MAIN, &fill, "FILL-DONE").await;
    check(&mut h, "primary filled").await;

    h.emit(MAIN, "\x1b[?1049h\x1b[Halt-one ALT-ON", "ALT-ON")
        .await;
    check(&mut h, "alternate screen entered over content").await;

    h.emit(MAIN, "\x1b[?1049lPRIMARY-BACK", "PRIMARY-BACK")
        .await;
    check(&mut h, "primary screen restored").await;

    h.emit(MAIN, "\x1b[?47h\x1b[Hkept\x1b[?47lP47", "P47").await;
    h.emit(MAIN, "\x1b[?47hS47", "S47").await;
    check(&mut h, "alternate screen kept across 47").await;
    h.emit(MAIN, "\x1b[?47lP47-OFF", "P47-OFF").await;
    check(&mut h, "back from 47").await;

    h.emit(MAIN, "\x1b[2J\x1b[?7l\x1b[3;1Hno wrap ....................................................................... END\x1b[?7h", "END").await;
    check(&mut h, "autowrap off").await;

    h.emit(
        MAIN,
        "\x1b[2J\x1b[3;8r\x1b[?6h\x1b[2;1Horigin\x1b[?6l\x1b[r\x1b[12;1HORIGIN-DONE",
        "ORIGIN-DONE",
    )
    .await;
    check(&mut h, "origin mode inside margins").await;

    h.emit(
        MAIN,
        "\x1b[2J\x1b[H\x1b[4h12345\x1b[1;1Hab\x1b[4lINS-DONE",
        "INS-DONE",
    )
    .await;
    check(&mut h, "insert mode").await;

    h.emit(
        MAIN,
        "\x1b[2J\x1b[H\x1b[5mblink\x1b[8mhid\x1b[0m \x1b[9mstrike\x1b[29m\x1b[25m SGR-DONE",
        "SGR-DONE",
    )
    .await;
    check(&mut h, "blink, conceal and strikethrough").await;
}

/// The server-backed renderer shares the compositor but consumes an
/// independent stream for each pane. Compare what a real terminal would
/// show across all the transitions that invalidate a previous frame.
#[test]
fn server_backed_panes_survive_overlay_restore_split_zoom_and_reflow() {
    use mpx::rex::{
        tui::{App, Mode},
        workspace::Board,
    };
    use mpx::vt::VtScreen;
    use serde_json::json;

    fn check(app: &mut App, term: &mut VtScreen, step: &str) {
        term.feed(&app.frame().unwrap());
        for pane in &app.board().panes {
            let id = &pane.item.id;
            let (screen, area) = app.screen(id).unwrap();
            let first = screen.grid().rows.saturating_sub(usize::from(area.height));
            for row in 0..area.height as usize {
                for col in 0..area.width as usize {
                    let want = screen
                        .grid()
                        .get_cell(col, first + row)
                        .copied()
                        .unwrap_or_default();
                    let got = term
                        .grid()
                        .get_cell(area.x as usize + col, area.y as usize + row)
                        .copied()
                        .unwrap_or_default();
                    assert_eq!(
                        (got.c, got.combining),
                        (want.c, want.combining),
                        "{step} {id} at ({col},{row})\n{}",
                        term.snapshot()
                    );
                    if pane.focused {
                        assert_eq!(got.style, want.style, "{step} {id} at ({col},{row})");
                    }
                }
            }
        }
    }

    let mut data = json!({
        "client_id":"desktop","server_status":{"instance_id":"one","host_id":"h"},
        "attach_all":{"sessions":[{"session_id":"s","label":"editing"}]},
        "selected_session":{"view":{"session_id":"s","active_window_id":"w","windows":[{
            "window_id":"w","focused_block_id":"r","layers":[{
                "blocks":[{"block_id":"l"},{"block_id":"r"}],
                "layout":{"rect":[0,0,1,1],"split":{"split_id":"split","direction":"horizontal","ratio":0.5,
                    "before":{"rect":[0,0,0.5,1],"block_id":"l"},
                    "after":{"rect":[0.5,0,0.5,1],"block_id":"r"}}}
            }]
        }]}}
    });
    let mut app = App::new(&Config::default(), Default::default(), (117, 28)).unwrap();
    let mut term = VtScreen::new(117, 28);
    assert!(app.view("Local", Board::bootstrap(&data, None).unwrap(), true));
    app.feed("l", numbered_lines("left", 33).as_bytes());
    app.feed("r", numbered_lines("right", 28).as_bytes());
    check(&mut app, &mut term, "initial");
    for sequence in [VIM_LIKE, WIDE, "\x1b[?1049l", "tail\r\n"] {
        // Even a UTF-8 sequence or an escape may cross packet boundaries.
        for part in sequence.as_bytes().chunks(7) {
            app.feed("r", part)
        }
        check(&mut app, &mut term, "editor");
    }
    for (mode, heading) in [
        (Mode::Picker, "Hosts and sessions"),
        (Mode::Help, "Prefix shortcuts"),
    ] {
        app.mode = mode;
        term.feed(&app.frame().unwrap());
        assert!(term.snapshot().contains(heading));
        app.feed("l", b"\x1b[Hupdated");
        app.mode = Mode::Normal;
        check(&mut app, &mut term, "back to panes");
    }
    term.grid_mut().resize(85, 24);
    app.resize((85, 24));
    check(&mut app, &mut term, "resize");
    data["selected_session"]["view"]["windows"][0]["zoomed_block_id"] = json!("r");
    app.view("Local", Board::bootstrap(&data, None).unwrap(), false);
    app.feed("r", WIDE.as_bytes());
    check(&mut app, &mut term, "zoom");
    app.feed(
        "r",
        b"\x1b]52;c;SGVsbG8=\x07\x1bPtmux;\x1b\x1b]52;c;SGVsbG8=\x07\x1b\\",
    );
    check(&mut app, &mut term, "remote controls suppressed");
    assert!(term.take_passthroughs().is_empty());

    // Another device controls the PTY. A desktop resize must never rewrap
    // these cells, even when its viewport clips the cursor temporarily.
    use mpx::rex::workspace::Frame;
    let mut phone = VtScreen::new(39, 60);
    phone.feed(b"\x1b[1;37H1234567\x1b[12;33Houtside");
    app.apply("r", Frame::Snapshot(Box::new(phone)));
    check(&mut app, &mut term, "portrait");
    assert!(!term.grid().cursor.visible);
    app.feed("r", "\x1b[58;1H東京\x1b[58;27Hwaiting".as_bytes());
    check(&mut app, &mut term, "prompt at bottom");
    assert_eq!(term.grid().cursor.y, 20);
    assert!(term.grid().cursor.visible);
    for (w, h) in [(23, 10), (39, 14), (39, 12), (39, 16), (91, 65)] {
        term.grid_mut().resize(w, h);
        app.resize((w as u16, h as u16));
        check(&mut app, &mut term, "local viewport");
        let (s, _) = app.screen("r").unwrap();
        assert_eq!((s.grid().cols, s.grid().rows), (39, 60));
        assert_eq!(term.grid().cursor.visible, w >= 39);
        if w >= 39 {
            assert_eq!(term.grid().cursor.y, 57 - 60usize.saturating_sub(h - 1));
        }
    }
    assert!(term.snapshot().contains("4567"));
    assert!(term.snapshot().contains("outside"));
    app.apply(
        "r",
        Frame::Resize(mpx::rex::layout::TerminalSize {
            cols: 39,
            rows: 23,
            cell: None,
        }),
    );
    check(&mut app, &mut term, "host resize");
    assert_eq!(app.screen("r").unwrap().0.grid().rows, 23);
}

#[test]
fn overlapping_server_panes_repaint_the_underlying_area_after_minimize() {
    use mpx::rex::{tui::App, workspace::Board};
    use mpx::vt::VtScreen;
    use serde_json::json;

    let mut view = json!({"session_id":"s","active_window_id":"w","windows":[{"window_id":"w",
        "focused_block_id":"popup","layers":[
        {"kind":"tiled","blocks":[{"block_id":"back"}],"layout":{"rect":[0.,0.,1.,1.],"block_id":"back"}},
        {"kind":"floating","layer_id":"layer","blocks":[{"block_id":"popup"}],
            "layout":{"rect":[0.25,0.2,0.5,0.5],"block_id":"popup"}}
    ]}]});
    let mut app = App::new(&Config::default(), Default::default(), (80, 21)).unwrap();
    let mut term = VtScreen::new(80, 21);
    let board = Board::default().with_view(&view).unwrap();
    app.view("Local", board, true);
    app.feed("back", b"\x1b[5;21Hbehind here");
    app.feed("popup", "浮窗 test".as_bytes());
    term.feed(&app.frame().unwrap());
    assert!(term.snapshot().contains("浮窗 test"));
    assert!(!term.snapshot().contains("behind here"));
    app.feed("back", b"\x1b[5;21Hrunning now");
    term.feed(&app.frame().unwrap());
    assert!(term.snapshot().contains("浮窗 test"));
    view["windows"][0]["layers"][1]["state"] = json!("minimized");
    view["windows"][0]["focused_block_id"] = json!("back");
    app.view("Local", Board::default().with_view(&view).unwrap(), false);
    term.feed(&app.frame().unwrap());
    assert!(term.snapshot().contains("running now"));
    assert!(!term.snapshot().contains("浮窗"));
    assert_eq!(term.grid().cursor.x, 31);
}
