import { shared } from "./share.ts";

const supported = typeof URL.canParse === "function";
const page =
  supported && shared(await fetch("invite", { cache: "no-store" }).then((r) => r.text()));
const prompt = document.querySelector<HTMLElement>("#says")!;
const words = prompt.querySelector("p")!;
const button = prompt.querySelector("button")!;
function welcome(title: string) {
  const heading = document.createElement("h1");
  heading.textContent = title;
  prompt.prepend(heading);
  prompt.classList.add("welcome");
  prompt.hidden = false;
  button.addEventListener(
    "click",
    () => {
      heading.remove();
      prompt.classList.remove("welcome");
    },
    { once: true },
  );
}

function failed(message: string) {
  welcome("Can’t open this link");
  words.textContent = message;
  button.hidden = true;
}

if (!supported) {
  failed("Update Android System WebView to open shared sessions.");
} else if (!page) {
  failed(
    "Share a complete link from phux. For a pairing code, open phux and tap Paste pairing link.",
  );
} else {
  const host = new URL(page.searchParams.get("url")!).host;
  const start = () => {
    prompt.hidden = true;
    // The Android bundle takes the address from memory instead of location.href.
    const session = globalThis as typeof globalThis & { phuxInvite?: string };
    session.phuxInvite = page.href;
    page.hash = "";
    const script = document.createElement("script");
    script.type = "module";
    script.src = "phux.js";
    script.onload = () => delete session.phuxInvite;
    script.onerror = () => {
      delete session.phuxInvite;
      failed("Couldn’t open this session. Update Android System WebView and try again.");
    };
    document.head.append(script);
  };
  // The client has its own consent step before consuming a one-time ticket.
  if (page.hash.startsWith("#ticket=")) start();
  else {
    welcome("Shared session");
    words.textContent = `Connect to ${host} to view this session. Only continue if you recognize this computer.`;
    button.textContent = "View session";
    button.onclick = start;
  }
}
