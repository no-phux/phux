//! Client frames about an `AgentSession`. It owns none: its stream is
//! raw-profile with no history beyond its bootstrap (ADR-0103 §4) and it takes
//! no input. Each refusal keeps the connection.
