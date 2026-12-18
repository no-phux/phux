const STATES = ["blocked", "working", "done", "idle", "unknown"];
const ATTENTION = ["high", "normal", "low", "none"];

/** @param {string} terminal */
function paneNumber(terminal) {
    return Number(terminal.slice(terminal.lastIndexOf("@") + 1));
}

/** @param {string[]} order @param {string} value */
function rank(order, value) {
    const at = order.indexOf(value);
    return at < 0 ? order.length : at;
}

/** @param {PhuxAgent} a @param {PhuxAgent} b */
function urgentFirst(a, b) {
    return rank(ATTENTION, a.attention) - rank(ATTENTION, b.attention) ||
        rank(STATES, a.state) - rank(STATES, b.state) ||
        paneNumber(a.terminal) - paneNumber(b.terminal);
}

module.exports = { STATES, ATTENTION, urgentFirst };
