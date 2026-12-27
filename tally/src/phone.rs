//! Tally on a phone or a tablet: its window is the shell's phone layout over
//! the same workspace as on a computer. What the phone itself is asked for
//! (the safe area, the keyboard, the folders) is dotts-phone's.
//!
//! Launch options (`scripts/run ios -- --dark --show tally:/list/today`):
//! `--dark` and `--light` hold the theme, `--show <place>` starts there.

use gpui_kit::App;

dotts_phone::entry!(dotts_phone::Phone { name: "tally" }, dotts_shell::assets::Assets, start);

fn start(cx: &mut App) {
    dotts_phone::shell::prepare();
    let args = dotts_phone::launch_args();
    if let Some(show) = args.iter().position(|arg| arg == "--show").and_then(|at| args.get(at + 1)) {
        dotts_shell::app::set_var("SHOW", show.clone());
    }
    crate::boot(cx);
    dotts_phone::shell::PhoneWindow::new(crate::touch::layout()).over(crate::workspace).open(cx, |_, cx| crate::draw_at_size(cx));
}
