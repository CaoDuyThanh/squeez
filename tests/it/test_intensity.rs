use std::path::PathBuf;

use squeez::config::{Config, Mode};
use squeez::context::intensity::{budget, for_mode, scale, Intensity};

fn sessions_dir() -> PathBuf {
    std::env::temp_dir().join(format!("squeez-intensity-{}", std::process::id()))
}

/// Acceptance 6: the same command gets the same level at 10% and at 95% of the
/// window. Context usage never selects or forces a mode.
#[test]
fn context_usage_never_changes_the_level() {
    let dir = sessions_dir();
    for mode in [Mode::Normal, Mode::Ultra] {
        let c = Config { mode, context_window_tokens: 200_000, ..Config::default() };
        let at_ten_percent = squeez::context::pre_pass(&c, &dir, 20_000).1;
        let at_ninety_five = squeez::context::pre_pass(&c, &dir, 190_000).1;
        assert_eq!(at_ten_percent, at_ninety_five, "mode {mode:?}");
        assert_eq!(at_ten_percent, for_mode(&c), "mode {mode:?}");
    }
}

#[test]
fn mode_defaults_to_normal() {
    assert_eq!(Config::default().mode, Mode::Normal);
    assert_eq!(for_mode(&Config::default()), Intensity::Normal);
}

#[test]
fn mode_is_read_from_config() {
    assert_eq!(Config::from_ini("mode = ultra").mode, Mode::Ultra);
    assert_eq!(Config::from_ini("mode = normal").mode, Mode::Normal);
}

/// Old `lite` and `full` configs keep loading, as Normal.
#[test]
fn legacy_lite_and_full_parse_as_normal() {
    assert_eq!(Config::from_ini("mode = lite").mode, Mode::Normal);
    assert_eq!(Config::from_ini("mode = full").mode, Mode::Normal);
}

/// Deprecated keys still load without error and no longer pick the level.
#[test]
fn deprecated_context_pressure_keys_still_load_and_do_nothing() {
    let c = Config::from_ini(
        "adaptive_intensity = false\nultra_trigger_pct = 0.10\namplification_aware = true\n",
    );
    assert_eq!(c.mode, Mode::Normal);
    assert_eq!(for_mode(&c), Intensity::Normal);
}

#[test]
fn ultra_scales_caps_and_normal_keeps_them() {
    let c = Config::default();
    assert_eq!(scale(&c, Intensity::Normal).max_lines, c.max_lines);
    assert!(scale(&c, Intensity::Ultra).max_lines < c.max_lines);
    assert_eq!(budget(&c), budget(&c));
}
