---
group: customize
order: 0.7
nav: In a browser
---

# phux in a browser

The same sessions, tiles and keys as in a terminal, in a browser's tab. It needs a phux 2.0 server.

## On this computer

```sh
phux web            # prints an address, and opens it
phux web work       # with the session `work`
phux web --no-open  # only prints it
```

It runs until you press Ctrl-C, and ends with its terminal and its shell, also in the background. Run in a pane, it opens nothing by itself: click the address.

- **Only this computer reaches it.** It listens on 127.0.0.1, on a port of its own, or on the one that `--port` names.
- **The address has a secret in it**, a new one each time. Whoever has the address can use phux as you for as long as
  the command runs, so do not show it. After a reload the page has forgotten the secret: open the address again.
- **One page at a time.** When another page opens with the same address, the first one closes and says so, and so does
  the terminal.
- **The page may do what the command may do.** Started in a pane, it can't agree to what
  only a person may, just like any other program there. When that pane ends, so does the page.
- **The page shows only this phux.** An address that names another server shows nothing here.

A [machine policy](./machine-policy.md) that sets `websocket-origins` turns `phux web` off.

## From a link

A link opens the same page. The server says what it gives, and the page offers no more than that. A share link only looks: the server takes no typing from
it, there is no keyboard, and the bar says `view only`. The secret stands behind the `#` of
the link. A browser does not send that part to the page's server, and the page takes it out of the address before it does anything else.

An invitation for a browser (`phux chat invite plan Ana --browser`, `phux pair --only plan --browser`) lets in one person,
once. What they may do there: [Guests in a browser](./security.md#guests-in-a-browser). The page asks before it uses it up: press **Come in**. Then it is good
for that tab, also after a reload, until you close the tab or the invitation ends. A tab that you duplicate is the same
guest. If the browser can't save the secret, reloading ends your access. Ask for a new invitation to come back.

Any other invitation is for a computer or a phone with phux. The page says so and leaves
it unused.

A browser connects only to a computer whose certificate it trusts, and the one that phux makes for itself is none. Put
something with such a certificate in front of phux, such as `tailscale serve`: [how](./remote-reference.md#share-links).
Giving phux the certificate is not enough: in paired mode it also asks for one of the client, and Chromium then gives up.

Some browsers ask first whether link.phux.computer may reach devices on your network, and your computer can be one of them, also over
Tailscale. Allow it, or there is no connection. The page says so while it waits, and when that was refused.

## Keys, touch and pictures

- Keys go to phux as in a terminal, `C-a` first ([Keys](./keys.md)). Some belong to the browser, such as Ctrl-W and Ctrl-T; use the
  palette for what they would do: `C-a` and then Space.
- On a Mac, Option writes letters, and Command stays with the browser.
- Copy and paste use the browser's clipboard. When a program copies something and the browser wants a click first, the
  page asks for one.
- On a phone, tap to click and to open the keyboard, hold for the menu, and move a finger to scroll. A row of keys has
  esc, tab, ctrl, alt, the arrows and all commands.
- PNG pictures are drawn. Others are named, not shown.
- The page follows the light or dark setting of your system.

When the connection is lost, the page keeps what it showed and dials again by itself.
What starts another program beside phux, such as a plugin or `ssh` to another computer, needs phux itself.
