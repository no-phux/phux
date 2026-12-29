use rune::Key;

use super::event;

#[test]
fn delete_and_the_function_keys_of_a_hardware_keyboard_have_names() {
    let key = |name: &str| event(name, false, false, false, false).map(|event| event.key.clone());
    assert_eq!(key("Delete"), Ok(Key::Delete));
    for n in 1..=12 {
        assert_eq!(key(&format!("F{n}")), Ok(Key::Function(n)));
    }
    for name in ["", "F0", "F13"] {
        assert!(key(name).is_err(), "{name}");
    }
}
