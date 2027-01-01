// Text in one document, looked for in a world of phux's own, whose names the
// page's scripts do not see. What the page is made of stays as it is: the
// browser draws the marks beside it.
//
// All of this is a function of one argument. `what` says what to do:
// - `text`: all text that is drawn, a line for each block.
// - `look`: mark every match, and say which one is next.
// - `go`: that match is the current one now. Says where in `element` it is.
// - `element`: the one that the current match is in.
// - `leave`: there is no current one here any more.
// - `end`: leave no trace.
asked => {
  const MARKS = "phux-find", NOW = "phux-find-now";
  const MOST_LETTERS = 2 * 1024 * 1024, MOST_MATCHES = 10000, MOST_MS = 500;
  // The page has no name for this one, nor has an element of it.
  const KEY = Symbol.for("phux.find");
  const mine = self[KEY] ??= { matches: [], now: null, element: null };

  // An element of a form or of the document may be called as these are, and
  // would then be found in their place.
  const getter = (of, name) => {
    const { get } = Object.getOwnPropertyDescriptor(of.prototype, name);
    return node => get.call(node);
  };
  const typeOf = getter(Node, "nodeType"), parentOf = getter(Node, "parentNode");
  const nameOf = getter(Element, "localName"), shadowOf = getter(Element, "shadowRoot");
  const boxesOf = element => Element.prototype.getClientRects.call(element);
  const ELEMENT = 1, TEXT = 3, FRAGMENT = 11;
  /** The element that a node is in, also when only a shadow is between. */
  const above = node => {
    const parent = parentOf(node);
    const element = parent && typeOf(parent) === FRAGMENT ? parent.host : parent;
    return element && typeOf(element) === ELEMENT ? element : null;
  };

  /** All text that is drawn, and which part of it is where. */
  const collect = () => {
    // Text in these is drawn in another way or not at all.
    const CLOSED = new Set(["script", "style", "noscript", "template", "title", "desc", "textarea",
      "select", "iframe", "video", "audio", "canvas"]);
    const until = performance.now() + MOST_MS;
    const known = new Map(), out = [], pieces = [];
    let length = 0, isSpaced = true, isEnded = true, block = null, seen = 0, more = false;

    const about = element => {
      const was = known.get(element);
      if (was) return was;
      const style = getComputedStyle(element);
      const parent = above(element), within = parent && about(parent);
      const flows = within && /^(inline|contents|ruby)/.test(style.display);
      const shows = flows ? within.shows : Element.prototype.checkVisibility.call(element);
      const is = {
        block: flows ? within.block : element,
        shows,
        isGone: style.display === "" || style.display === "none" || CLOSED.has(nameOf(element)),
        isSeen: shows && style.visibility === "visible",
        keeps: style.whiteSpaceCollapse !== "collapse",
      };
      known.set(element, is);
      return is;
    };
    const put = (text, node, from) => {
      if (text === "") return;
      if (node) pieces.push({ at: length, node, from });
      out.push(text);
      length += text.length;
      isEnded = false;
    };
    const ends = () => {
      if (!isEnded) put("\n", null, 0);
      isEnded = isSpaced = true;
    };
    const add = (node, keeps) => {
      const text = node.data.slice(0, MOST_LETTERS);
      more ||= text.length < node.data.length;
      if (keeps) {
        put(text, node, 0);
        isSpaced = false;
        return;
      }
      let from = 0;
      // Any space is drawn as one.
      for (const run of text.matchAll(/[ \t\n\f\r]+/g)) {
        put(text.slice(from, run.index), node, from);
        from = run.index + run[0].length;
        if (run.index > 0 || !isSpaced) put(" ", node, run.index);
        isSpaced = true;
      }
      put(text.slice(from), node, from);
      if (from < text.length) isSpaced = false;
    };
    const filter = node =>
      typeOf(node) === ELEMENT && about(node).isGone ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT;
    const walk = root => {
      const what = NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT;
      const walker = Document.prototype.createTreeWalker.call(document, root, what, filter);
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        more ||= length > MOST_LETTERS || (++seen % 256 === 0 && performance.now() > until);
        if (more) return;
        if (typeOf(node) === TEXT) {
          const element = above(node), is = element && about(element);
          if (!is?.isSeen) continue;
          if (is.block !== block) ends();
          block = is.block;
          add(node, is.keeps);
          continue;
        }
        if (nameOf(node) === "br" || about(node).block === node) ends();
        const shadow = shadowOf(node);
        if (shadow) walk(shadow);
      }
    };
    walk(document);
    return { text: out.join("").replaceAll("\u00a0", " "), pieces, more };
  };

  /** In small letters, every letter where it was. */
  const fold = text => {
    const small = text.toLowerCase();
    if (small.length === text.length) return small;
    return Array.from(text, letter => {
      const one = letter.toLowerCase();
      return one.length === letter.length ? one : letter;
    }).join("");
  };

  const ruler = new Range();
  /** Where a match is drawn, unless it is not. */
  const boxOf = match => {
    try {
      ruler.setStart(match.startContainer, match.startOffset);
      ruler.setEnd(match.endContainer, match.endOffset);
    } catch {
      return null; // The page changed it.
    }
    return ruler.getClientRects()[0] ?? null;
  };
  const isInView = box => box !== null && box.bottom > 0 && box.top < innerHeight;

  const look = ({ text, exact, step }) => {
    // A frame that nobody sees.
    if (innerWidth < 2 || innerHeight < 2) return { of: 0, more: false, next: null, has: false };
    const all = collect(), as = exact ? text => text : fold;
    const hay = as(all.text), needle = as(text.replaceAll("\u00a0", " "));
    const places = [];
    let more = all.more;
    for (let at = hay.indexOf(needle); at >= 0; at = hay.indexOf(needle, at + needle.length)) {
      if (places.length === MOST_MATCHES) {
        more = true;
        break;
      }
      places.push(at);
    }
    const where = at => {
      let [low, high] = [0, all.pieces.length - 1];
      while (low < high) {
        const middle = (low + high + 1) >> 1;
        if (all.pieces[middle].at <= at) low = middle; else high = middle - 1;
      }
      const piece = all.pieces[low];
      return [piece.node, piece.from + at - piece.at];
    };
    mine.matches = places.map(at => {
      const [startContainer, startOffset] = where(at);
      const [endContainer, last] = where(at + needle.length - 1);
      return new StaticRange({ startContainer, startOffset, endContainer, endOffset: last + 1 });
    });
    const marks = new Highlight();
    for (const match of mine.matches) marks.add(match);
    CSS.highlights.set(MARKS, marks);

    // Go on from the current one, but look anew from a view it is not in.
    let now = null;
    if (mine.now && (step !== 0 || isInView(boxOf(mine.now)))) {
      const { startContainer: node, startOffset: from } = mine.now;
      const piece = all.pieces.findLast(piece => piece.node === node && piece.from <= from);
      if (piece) now = piece.at + from - piece.from;
    }
    let next;
    if (now === null) next = mine.matches.findIndex(match => boxOf(match)?.bottom > 0);
    else if (step < 0) next = places.findLastIndex(at => at < now);
    else next = places.findIndex(at => step > 0 ? at > now : at >= now);
    return { of: places.length, more, next: next < 0 ? null : next, has: now !== null };
  };

  const go = ({ index }) => {
    const match = mine.matches[index];
    mine.now = match;
    const mark = new Highlight(match);
    mark.priority = 1;
    CSS.highlights.set(NOW, mark);
    const box = boxOf(match);
    let element = above(match.startContainer);
    while (element && boxesOf(element).length === 0) element = above(element);
    mine.element = element;
    if (!box || !element) return null;
    const around = Element.prototype.getBoundingClientRect.call(element);
    return { x: box.x - around.x, y: box.y - around.y, width: box.width, height: box.height };
  };
  const leave = () => {
    mine.now = mine.element = null;
    CSS.highlights.delete(NOW);
  };

  switch (asked.what) {
    case "text": {
      // Half a letter could not be sent.
      return collect().text.toWellFormed();
    }
    case "look": return look(asked);
    case "go": return go(asked);
    case "element": return mine.element;
    case "leave": return leave();
    case "end":
      leave();
      CSS.highlights.delete(MARKS);
      delete self[KEY];
  }
}
