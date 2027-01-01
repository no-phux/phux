use phux_design::Rgb8;
use phux_design::tokens::{Finish, finish};

#[test]
fn angular_is_flat_and_classic_keeps_client_defaults() {
    assert_eq!(
        finish("angular"),
        Some(Finish {
            control: 0.0,
            panel: 0.0,
            pill: 0.0,
            icon: 0.0,
            depth: 0.0,
        })
    );
    assert_eq!(finish("classic"), None);
    assert_eq!(finish("unknown"), None);
}

#[test]
fn cyber_terminal_supplies_colours_independently_of_the_finish() {
    let cyber = phux_design::catalog::catalog()
        .find("cyber-terminal")
        .unwrap();
    assert_eq!(finish(cyber.id), None);
    assert_eq!(cyber.accent, Some(Rgb8::hex(0x26_FF82)));
    assert_eq!(cyber.good, Some(Rgb8::hex(0x78_FFAB)));
    assert_eq!(cyber.quiet, Some(Rgb8::hex(0x83_BCAB)));
}
