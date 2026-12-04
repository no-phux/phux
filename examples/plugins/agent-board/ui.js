// The agent board: this session's agents in the sidebar, a count in the
// title bar, and a palette command that walks through them.
const plugin = require("@phux/plugin");
const ui = require("@phux/ui");
const states = require("./states");

module.exports = plugin.define((ctx) => {
  const Panes = ctx.GetService("Panes");
  const Actions = ctx.GetService("Actions");

  // The agent "Show the Next Agent" goes to. Hot state: a save that
  // reloads the script keeps it.
  let next = 0;
  ctx.BindHotState(
    () => ({ next }),
    (saved) => {
      next = saved.next || 0;
    },
  );

  const agents = () => Panes.List().filter((pane) => pane.agent);

  const row = (pane) => {
    const state = states.of(pane);
    return ui.row(
      {
        key: `agent-${pane.index}`,
        w: "full",
        h: 24,
        px: 8,
        gap: 8,
        radius: 6,
        align: "center",
        hover: "hover",
        // A press is a gesture, and only a gesture may show a pane.
        onPress() {
          Panes.Focus(pane.id);
        },
      },
      [
        ui.text(states.label(pane), { size: 12, color: "text", grow: 1, truncate: true }),
        ui.text(state.word, { size: 11, color: state.ink }),
      ],
    );
  };

  ctx.AddSidebarSection({
    id: "agents",
    title: "Agents",
    render() {
      const list = agents();
      const rows = list.length
        ? list.map(row)
        : [ui.text("No agents in this session", { key: "none", size: 12, color: "text-secondary", px: 8 })];
      rows.push(
        ui.row(
          {
            key: "inspect",
            w: "full",
            h: 22,
            px: 8,
            radius: 6,
            align: "center",
            hover: "hover",
            // One of the plugin's own [[actions]], run by the window from a press.
            onPress() {
              Actions.Run("inspect");
            },
          },
          [ui.text("Print the action context", { size: 11, color: "text-secondary" })],
        ),
      );
      return ui.col({ w: "full", gap: 2 }, rows);
    },
  });

  ctx.AddStatusItem({
    id: "count",
    render() {
      const list = agents();
      const waiting = list.filter((pane) => pane.state === "blocked").length;
      const words = `${list.length} ${list.length === 1 ? "agent" : "agents"}`;
      // A press on the count opens the panel. The window keys the item's
      // root, so the pressable row sits inside it.
      const open = () => ctx.OpenPanel();
      return ui.row({ align: "center" }, [
        ui.row({ key: "agent-count", h: 22, px: 6, gap: 6, radius: 6, align: "center", hover: "hover", onPress: open }, [
          ui.text(words, { size: 12, color: "text-secondary" }),
          ...(waiting ? [ui.text(`${waiting} ${waiting === 1 ? "needs" : "need"} you`, { size: 12, color: "needs-you" })] : []),
        ]),
      ]);
    },
  });

  // A panel: every agent with its folder. It opens only from a gesture,
  // here a press on the title bar count, and Escape closes it.
  ctx.AddPanel({
    id: "details",
    title: "Agents in this session",
    render() {
      const list = agents();
      if (!list.length) return ui.text("No agents in this session", { size: 12, color: "text-secondary" });
      return ui.col(
        { w: "full", gap: 8 },
        list.map((pane) => {
          const state = states.of(pane);
          return ui.col({ key: `detail-${pane.index}`, w: "full", gap: 2 }, [
            ui.row({ w: "full", gap: 8, align: "center" }, [
              ui.text(states.label(pane), { size: 13, color: "text", grow: 1, truncate: true }),
              ui.text(state.word, { size: 12, color: state.ink }),
            ]),
            ui.text(pane.cwd || "no folder", { size: 11, color: "text-secondary", mono: true, truncate: true }),
          ]);
        }),
      );
    },
  });

  ctx.AddCommand({
    id: "next",
    title: "Show the Next Agent",
    // Picking a palette command is a gesture too.
    run() {
      const list = agents();
      if (!list.length) return;
      next %= list.length;
      Panes.Focus(list[next].id);
      next += 1;
    },
  });
});
