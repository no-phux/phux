// How the board names an agent's state, and the window colour it reads in.
// Colours are the window's named inks, so the board follows the theme.
const STATES = {
  blocked: { word: "needs you", ink: "needs-you" },
  working: { word: "working", ink: "working" },
  done: { word: "done", ink: "text-secondary" },
  idle: { word: "idle", ink: "text-secondary" },
};

exports.of = (pane) => STATES[pane.state] || { word: pane.state || "no state", ink: "faint" };

// "claude · fix the flaky test", or the agent alone when the pane has no title.
exports.label = (pane) => (pane.title ? `${pane.agent} · ${pane.title}` : pane.agent);
