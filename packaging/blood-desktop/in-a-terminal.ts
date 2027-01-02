// Only for the rehearsal: runs COMMAND in a terminal of 80 by 24. What comes to stdin is typed, what it shows goes to stdout.
// `script` of macOS takes no pipe for a stdin.
const child = Bun.spawn(process.argv.slice(2), {
  terminal: { cols: 80, rows: 24, data: (_, bytes) => void process.stdout.write(bytes) },
});
void (async () => {
  for await (const typed of Bun.stdin.stream()) child.terminal?.write(typed);
})();
process.exit(await child.exited);
