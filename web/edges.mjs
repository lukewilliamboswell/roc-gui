// What the services of the page ask of the browser. `crates/web/src/services`
// decides what may be asked, and what becomes of the answers.

import { assetUrl } from "./assets.mjs";

export class Edges {
  /** @param {Map<string, string>} assets the files that the application ships */
  constructor(assets) {
    this.assets = assets;
  }

  // -- Values that stay --

  kept(key) {
    return localStorage.getItem(key) ?? undefined;
  }

  keep(key, value) {
    if (value === undefined) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  }

  // -- The clipboard and links --

  async copyText(text) {
    await navigator.clipboard.writeText(text);
  }

  async copyPicture(png) {
    await navigator.clipboard.write([new ClipboardItem({ "image/png": png.slice(0, png.size, "image/png") })]);
  }

  /** Open a link beside the application, which stays. */
  open(url) {
    const link = document.createElement("a");
    link.href = url;
    link.target = "_blank";
    link.rel = "noopener noreferrer";
    link.click();
  }

  // -- Files that the person chooses --

  /** The files that the person chose, or null when they chose none. */
  pick(multiple, accept) {
    return new Promise((done) => {
      const input = document.createElement("input");
      input.type = "file";
      input.multiple = multiple;
      input.accept = accept;
      input.onchange = () => done([...input.files]);
      input.oncancel = () => done(null);
      input.click();
    });
  }

  /** A file that the application ships, as a promise of a blob. */
  asset(path) {
    if (!this.assets.has(path)) return undefined;
    return fetch(assetUrl(path)).then((response) => {
      if (!response.ok) throw new Error(`can't fetch the asset ${path}: ${response.status}`);
      return response.blob();
    });
  }

  /**
   * Tell of files that come to the page by themselves. A folder comes as null.
   * @param told hears `over(x, y, isFirst)`, `out()`, `dropped(x, y, files)`
   *   and `pasted(files)`, which answers whether the application took them
   */
  hearFiles(told) {
    const given = ({ items }) =>
      [...items].filter((item) => item.kind === "file").map((item) => (item.webkitGetAsEntry()?.isDirectory ? null : item.getAsFile()));
    const hear = (name, act) => addEventListener(name, act, { capture: true });
    const holds = (event) => event.dataTransfer?.types.includes("Files");
    let isOver = false;
    hear("dragover", (event) => {
      if (!holds(event)) return;
      event.preventDefault();
      told.over(event.clientX, event.clientY, !isOver);
      isOver = true;
    });
    hear("dragleave", (event) => {
      // It also comes for each element that the pointer leaves.
      if (!isOver || event.relatedTarget) return;
      isOver = false;
      told.out();
    });
    hear("drop", (event) => {
      if (!holds(event)) return;
      event.preventDefault();
      isOver = false;
      told.dropped(event.clientX, event.clientY, given(event.dataTransfer));
    });
    hear("paste", (event) => {
      const files = given(event.clipboardData);
      if (files.length === 0 || !told.pasted(files)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
    });
  }

  // -- Requests --

  /**
   * Let the page connect to these origins and to the application's own files,
   * and to nothing else from now on. The
   * browser holds redirects to it too, which a page can't look at.
   */
  restrict(origins) {
    // In a policy these two end a source.
    const assets = String(new URL("assets/", import.meta.url)).replaceAll(";", "%3B").replaceAll(",", "%2C");
    const allowed = this.assets.size ? [assets, ...origins] : origins;
    const rule = document.createElement("meta");
    rule.httpEquiv = "Content-Security-Policy";
    rule.content = `connect-src ${allowed.length ? allowed.join(" ") : "'none'"}`;
    document.head.append(rule);
  }

  /**
   * Send a request and take all of its answer.
   * @param {string[]} headers the application's, names and values in turn. The
   *   browser would send them on to another server, so then it follows nothing
   * @param told hears how many bytes have come, and of how many
   * @returns {{ status, headers: string[], body: Blob }}, or one of
   *   `refused: name`, `tooLarge`, `notGranted`, `offline`, `lost`
   *   and `failed`, which is 1 where the browser does not say why and 2 where
   *   it makes no such request
   */
  async fetch(method, url, headers, body, most, signal, told) {
    let request;
    try {
      request = new Request(url, {
        method,
        // As bytes, a text gets no media type that the application did not give.
        body: typeof body === "string" ? new TextEncoder().encode(body) : body,
        signal,
        redirect: headers.length ? "error" : "follow",
        // The person's cookies are not the application's to send.
        credentials: "omit",
        cache: "no-store",
        referrerPolicy: "no-referrer",
      });
      for (let at = 0; at < headers.length; at += 2) {
        request.headers.append(headers[at], headers[at + 1]);
        // A browser drops the headers that it keeps to itself.
        if (!request.headers.has(headers[at])) return { refused: headers[at] };
      }
    } catch (error) {
      console.error(`roc-gui: the browser makes no such request: ${error}`);
      return { failed: 2 };
    }
    let isBarred = false;
    const barred = ({ effectiveDirective, blockedURI }) => {
      isBarred ||= effectiveDirective === "connect-src" && url.startsWith(new URL(blockedURI).origin);
    };
    document.addEventListener("securitypolicyviolation", barred);
    let response;
    try {
      response = await fetch(request);
    } catch (error) {
      if (signal.aborted) throw error;
      // The browser reports a barred redirect in a task of its own.
      await new Promise((done) => setTimeout(done));
      if (isBarred) return { notGranted: true };
      return navigator.onLine ? { failed: 1 } : { offline: true };
    } finally {
      document.removeEventListener("securitypolicyviolation", barred);
    }
    // Of a packed body this is the packed length.
    const length = response.headers.get("content-encoding") ? null : response.headers.get("content-length");
    const total = length === null ? undefined : Number(length);
    const reader = response.body?.getReader();
    const pieces = [];
    let done = 0;
    try {
      while (reader) {
        const piece = total > most ? undefined : await reader.read();
        if (piece?.done) break;
        done += piece?.value.length ?? 0;
        if (!piece || done > most) {
          await reader.cancel();
          return { tooLarge: true };
        }
        pieces.push(piece.value);
        told(done, total);
      }
    } catch (error) {
      if (signal.aborted) throw error;
      return { lost: true };
    }
    return { status: response.status, headers: [...response.headers].flat(), body: new Blob(pieces) };
  }

  // -- The surroundings --

  /** How the person's region writes numbers, dates and times, in Unicode's
   * patterns. These are ten digits, the decimal, grouping and minus signs, the
   * sizes of the last group and of others, the least digits before a group, a
   * date, a time, twelve months, and the words for morning and afternoon. */
  region() {
    const language = navigator.language;
    // The application counts in this calendar, whichever the region prefers.
    const calendar = "gregory";
    const number = new Intl.NumberFormat(language, { useGrouping: "always" });
    const parts = (value) => number.formatToParts(value);
    const of = (list, type) => list.find((part) => part.type === type)?.value ?? "";
    const long = parts(-123456789012.5);
    const groups = long.filter((part) => part.type === "integer").map((part) => part.value.length);
    // Some languages group only what has two digits before the last group.
    const least = new Intl.NumberFormat(language).formatToParts(1234).some((part) => part.type === "group") ? 1 : 2;
    const digits = Array.from({ length: 10 }, (_, digit) => new Intl.NumberFormat(language, { useGrouping: false }).format(digit));

    const noon = new Date(2001, 1, 3, 13, 5);
    const fields = { day: ["d", "dd"], year: ["y", "yy"], hour: ["h", "hh"], minute: ["mm", "mm"], dayPeriod: ["a", "a"] };
    const pattern = (options) => {
      const format = new Intl.DateTimeFormat(language, { calendar, ...options });
      const is24 = !format.resolvedOptions().hour12;
      return format
        .formatToParts(noon)
        .map(({ type, value }) => {
          if (type === "literal") return /[a-z']/i.test(value) ? `'${value.replaceAll("'", "''")}'` : value.replaceAll("\u202f", " ");
          if (type === "month") return "MMM";
          const field = fields[type]?.[Number(value.length === 2)] ?? "";
          return type === "hour" && is24 ? (value.length === 2 ? "HH" : "H") : field;
        })
        .join("");
    };
    const time = new Intl.DateTimeFormat(language, { hour: "numeric", minute: "2-digit" });
    const half = (hour) => {
      const twelve = new Intl.DateTimeFormat(language, { hour: "numeric", hour12: true });
      return of(twelve.formatToParts(new Date(2001, 1, 3, hour)), "dayPeriod");
    };
    const month = new Intl.DateTimeFormat(language, { calendar, month: "short", day: "numeric" });
    return [
      ...digits,
      of(long, "decimal"),
      of(long, "group"),
      of(long, "minusSign"),
      `${groups.at(-1)}`,
      `${groups.at(-2)}`,
      `${least}`,
      pattern({ year: "numeric", month: "short", day: "numeric" }),
      pattern({ hour: time.resolvedOptions().hour12 ? "numeric" : "2-digit", minute: "2-digit" }),
      ...Array.from({ length: 12 }, (_, at) => of(month.formatToParts(new Date(2001, at, 3)), "month")),
      half(9),
      half(15),
    ];
  }

  zone() {
    return new Intl.DateTimeFormat().resolvedOptions().timeZone ?? "";
  }

  /** The minutes east of UTC at an instant. */
  offset(ms) {
    return -new Date(ms).getTimezoneOffset();
  }
}
