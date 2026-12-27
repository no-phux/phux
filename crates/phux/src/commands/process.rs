//! JSON CLI for local process control.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_requires_a_valid_operation_and_exact_execution() {
        let operation = "0123456789abcdef0123456789abcdef";
        let json = r#"{"authority":"aebagbafaydqqcikbmga2dqpca","resource":"aebagbafaydqqcikbmga2dqpca","activation":7,"instance":"abcdef1234567890abcdef1234567890"}"#;
        assert_eq!(parse_stop(operation, json).map(|pin| pin.activation), Ok(7));
        assert!(parse_stop(&"0".repeat(32), json).is_err());
        assert!(parse_stop(operation, "{}").is_err());
        assert!(parse_stop(operation, &json.replace(":7,", ":0,")).is_err());
    }
}
