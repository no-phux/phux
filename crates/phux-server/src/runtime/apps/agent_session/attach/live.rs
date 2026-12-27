//! The live half of an `AgentSession` attach: forward records after the cut.
//! A lagged consumer is replayed from the ring; if the ring already evicted
//! them, the generation is tombstoned (`OUTBOUND_GAP`) and re-bootstrapped:
//! an explicit gap, never silence.
