//! display-popup and display-menu: a popup's pty lifecycle, `-E`, key routing, and a menu's
//! selection and the commands it runs.
use mpx::keys::KeyCode;

use mpx::config::Config;
use mpx::tui::app::Mode;
use mpx::tui::frame;
use mpx::vt::Cell;

use super::support::{ECHO, Harness, MAIN, screen_text};

/// A harness on its first frame: where every popup and menu test starts.
async fn ready() -> Harness {
    let mut h = Harness::start(Config::default(), ECHO).await;
    h.frame().await;
    h
}

/// Runs `line`, which must open a menu.
async fn open_menu(h: &mut Harness, line: &str) {
    h.command(line).await;
    assert!(matches!(h.app.mode, Mode::Menu(_)), "menu opened");
}

#[tokio::test]
async fn a_popup_with_e_closes_when_its_command_exits() {
    let mut h = ready().await;
    h.command("display-popup -E -w 40 -h 10 'printf POPUP-OUT'")
        .await;
    assert!(matches!(h.app.mode, Mode::Popup(_)), "popup opened");
    h.until_popup("command exited", |popup| popup.exited).await;
    assert!(h.mode_is_normal(), "-E closes the popup at exit");
    assert_eq!(
        h.app.active_pane, MAIN,
        "the panes are back under the popup"
    );
}

#[tokio::test]
async fn a_popup_without_e_stays_up_after_its_command_and_the_next_key_closes_it() {
    let mut h = ready().await;
    h.command("display-popup -w 40 -h 10 'printf POPUP-OUT'")
        .await;
    h.until_popup("command exited", |popup| popup.exited).await;
    let drawn = h.frame().await;
    h.shown_then_closed(&drawn, &["POPUP-OUT"], KeyCode::Char('x'))
        .await;
}

#[tokio::test]
async fn popup_output_schedules_the_frame_that_shows_it() {
    use mpx::tui::app::needs_redraw;
    use std::time::Instant;

    let mut h = ready().await;
    h.command("display-popup -w 40 -h 10 'printf POPUP-OUT; sleep 5'")
        .await;
    h.app.pacing.drew(Instant::now());
    h.until_popup("popup output", |popup| {
        screen_text(popup).contains("POPUP-OUT")
    })
    .await;
    let due = h
        .app
        .pacing
        .frame_due
        .expect("popup output schedules a frame");
    assert!(
        needs_redraw(true, false, Some(due), due),
        "the frame is drawn once due, without waiting for a key or a tick"
    );
}

#[tokio::test]
async fn keys_go_to_a_running_popup_and_not_to_the_panes() {
    let script = "stty raw -echo; printf READY; exec cat";
    let mut h = ready().await;
    h.command(&format!("display-popup -w 40 -h 10 '{script}'"))
        .await;
    h.until_popup("popup ready", |popup| screen_text(popup).contains("READY"))
        .await;
    h.type_str("hi").await;
    h.key(KeyCode::Enter).await;
    h.until_popup("popup echoes the keys", |popup| {
        screen_text(popup).contains("hi")
    })
    .await;
    assert!(
        matches!(h.app.mode, Mode::Popup(_)),
        "the popup stays open for typing"
    );
    let pane = h.logs(MAIN).await;
    assert!(
        !pane.contains("hi\r"),
        "keys typed into the popup never reach the pane"
    );
    h.ctrl('c').await;
}

#[tokio::test]
async fn a_menu_runs_its_selected_item_on_enter() {
    let mut h = ready().await;
    open_menu(&mut h, "display-menu -T Pick Zoom z 'resize-pane -Z'").await;
    let drawn = h.frame().await;
    assert!(drawn.contains("Zoom"), "the menu lists its items\n{drawn}");
    h.key(KeyCode::Enter).await;
    assert!(h.mode_is_normal(), "running an item closes the menu");
    h.frame().await;
    assert!(h.app.zoomed(), "the selected item zoomed the pane");
}

#[tokio::test]
async fn an_item_key_runs_it_and_a_disabled_item_never_does() {
    let mut h = ready().await;
    open_menu(
        &mut h,
        "display-menu Zoom z 'resize-pane -Z' -Off o 'resize-pane -Z'",
    )
    .await;
    h.key(KeyCode::Char('o')).await;
    assert!(
        matches!(h.app.mode, Mode::Menu(_)),
        "a disabled item keeps the menu open"
    );
    h.key(KeyCode::Char('z')).await;
    assert!(
        h.mode_is_normal(),
        "the item's key runs it and closes the menu"
    );
    h.frame().await;
    assert!(h.app.zoomed(), "the item zoomed the pane");
}

#[tokio::test]
async fn escape_closes_a_menu_without_running_anything() {
    let mut h = ready().await;
    h.command("display-menu Zoom z 'resize-pane -Z'").await;
    h.closes_with(|mode| matches!(mode, Mode::Menu(_)), KeyCode::Esc)
        .await;
    h.frame().await;
    assert!(!h.app.zoomed(), "nothing ran");
}

async fn draw_unsynchronized(h: &mut Harness, mut check: impl FnMut(&mpx::vt::Grid)) {
    assert!(h.app.prepare_frame().await);
    let mut bytes = Vec::new();
    frame::draw_body(&mut h.app, &mut bytes).expect("draw without synchronized updates");
    for byte in bytes {
        h.terminal.feed(&[byte]);
        check(h.terminal.grid());
    }
}

fn cell_at(grid: &mpx::vt::Grid, x: usize, y: usize) -> Cell {
    *grid.get_cell(x, y).expect("visible cell")
}

#[tokio::test]
async fn menu_text_stays_visible_through_selection_and_wide_background_output() {
    let mut h = ready().await;
    open_menu(
        &mut h,
        "display-menu -x 8 -y 5 Alpha a 'display-message A' Bravo b 'display-message B'",
    )
    .await;
    assert!(h.frame().await.contains("Alpha"));
    let x = 10;
    let y = 6;
    assert!(cell_at(h.terminal.grid(), x, y).style.reverse);

    h.emit(MAIN, "\x1b[7;1H漢字abcdefghijklmnop", "abcdefghijklmnop")
        .await;
    h.key(KeyCode::Down).await;
    draw_unsynchronized(&mut h, |grid| {
        assert_eq!(cell_at(grid, x, y).c, 'A');
        assert_eq!(cell_at(grid, x, y + 1).c, 'B');
    })
    .await;

    let grid = h.terminal.grid();
    assert_eq!(cell_at(grid, 0, y).c, '漢');
    assert!(!cell_at(grid, x, y).style.reverse);
    assert!(cell_at(grid, x, y + 1).style.reverse);
}

#[tokio::test]
async fn popup_output_updates_without_blanking_unchanged_text() {
    let mut h = ready().await;
    h.command("display-popup -x 8 -y 5 -w 25 -h 4 'printf \"KEEP-old\"; read x; printf \"\\033[1;6Hnew\"'")
        .await;
    h.until_popup("first popup text", |popup| {
        screen_text(popup).contains("KEEP-old")
    })
    .await;
    assert!(h.frame().await.contains("KEEP-old"));

    h.key(KeyCode::Enter).await;
    h.until_popup("new popup text", |popup| {
        screen_text(popup).contains("KEEP-new")
    })
    .await;
    draw_unsynchronized(&mut h, |grid| {
        for (x, ch) in (9..).zip("KEEP-".chars()) {
            assert_eq!(cell_at(grid, x, 6).c, ch);
        }
    })
    .await;
    assert!(h.terminal.snapshot().contains("KEEP-new"));
}

#[tokio::test]
async fn shortcut_hud_stays_visible_through_wide_background_output() {
    let config = Config {
        which_key_delay_ms: 0,
        ..Config::default()
    };
    let mut h = Harness::start(config, ECHO).await;
    h.frame().await;
    h.ctrl('b').await;
    assert!(h.frame().await.contains("new window"));
    let hud = mpx::tui::render::hud_rect(h.app.viewport.0, h.app.rows.screen_h).unwrap();
    let y = usize::from(hud.y + 1);
    let x = usize::from(hud.x + 7);
    let output = format!("\x1b[{};1H漢{}END", y + 1, "x".repeat(x));
    h.emit(MAIN, &output, "END").await;
    draw_unsynchronized(&mut h, |grid| assert_eq!(cell_at(grid, x, y).c, 'n')).await;
    assert_eq!(cell_at(h.terminal.grid(), 0, y).c, '漢');

    h.key(KeyCode::Esc).await;
    assert!(!h.frame().await.contains("new window"));
    assert_eq!(cell_at(h.terminal.grid(), x, y).c, 'x');
}

#[tokio::test]
async fn sessions_palette_keeps_the_search_prompt_visible_while_typing() {
    let mut h = ready().await;
    assert!(h.prefixed_frame('s').await.contains("Sessions & Panes"));
    let row = h
        .terminal
        .grid()
        .screen_lines()
        .enumerate()
        .find_map(|(y, row)| row.iter().position(|cell| cell.c == '>').map(|x| (x, y)))
        .expect("search prompt");
    let (x, y) = row;
    h.key(KeyCode::Char('m')).await;
    draw_unsynchronized(&mut h, |grid| assert_eq!(cell_at(grid, x, y).c, '>')).await;
    assert_eq!(cell_at(h.terminal.grid(), x + 2, y).c, 'm');

    h.key(KeyCode::Esc).await;
    assert!(!h.frame().await.contains("Sessions & Panes"));
}
