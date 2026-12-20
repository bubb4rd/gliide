/**
 * Safe, zero-dependency Markdown parser for release notes (`ReleaseNotes`, `WhatsNew`).
 * Produces a typed AST rendered natively by Svelte (no `{@html}`) and avoids regex lookbehinds
 * so older WebKit builds never reject the chunk.
 */

export type InlineNode =
  | { kind: "text"; text: string }
  | { kind: "strong"; children: InlineNode[] }
  | { kind: "em"; children: InlineNode[] }
  | { kind: "code"; text: string }
  | { kind: "del"; children: InlineNode[] }
  | { kind: "link"; children: InlineNode[]; href: string };

export interface ReleaseChange {
  /** Optional bold or short colon-delimited lead rendered as the change's title. */
  lead: InlineNode[] | null;
  /** The body of the change item. */
  body: InlineNode[];
  /** Zero-based content entry index across the whole release notes (used for `limit` folding). */
  index: number;
}

export type ReleaseBlock =
  | { kind: "heading"; text: InlineNode[]; level: number; firstIndex: number }
  | { kind: "list"; items: ReleaseChange[] }
  | { kind: "paragraph"; content: InlineNode[]; index: number }
  | { kind: "quote"; content: InlineNode[]; index: number }
  | { kind: "code"; text: string; index: number };

export interface ParsedReleaseNotes {
  blocks: ReleaseBlock[];
  /** Total foldable content entries (list items, paragraphs, quotes, code blocks; excludes headings). */
  count: number;
}

/** A plain (non-bold) lead longer than this is a sentence with a colon in it, not a title. */
const PLAIN_LEAD_MAX = 48;
/** An explicit Markdown `**lead:**` title can be longer than a plain heuristic lead. */
const BOLD_LEAD_MAX = 120;

const HEADING_RE = /^(#{1,6})\s+(.+?)\s*#*\s*$/;
const LIST_ITEM_RE = /^\s*(?:[-*+•]|\d+[.)])\s+(.+)$/;
const FENCE_RE = /^\s*(`{3,}|~{3,})/;
const HR_RE = /^\s*(?:[-*_]\s*){3,}$/;
const QUOTE_RE = /^\s*>\s?(.*)$/;
/** A leading H1/H2 that repeats the card's own header ("What's new in 0.16.3" / "gliide 0.16.3"). */
const REDUNDANT_TITLE_RE = /^(?:what['’]s\s+new\b|gliide\s+v?\d|release\s+v?\d|v?\d+\.\d+)/i;

function isWordChar(ch: string | undefined): boolean {
  return ch !== undefined && /[A-Za-z0-9]/.test(ch);
}

/** Readable display label for a bare URL; the full URL stays on `href` and in its tooltip. */
export function formatUrlLabel(url: string): string {
  const compare = url.match(/^https?:\/\/github\.com\/[^/]+\/[^/]+\/compare\/([^/?#]+)/i);
  if (compare) return compare[1].replace("...", "…");
  const issue = url.match(/^https?:\/\/github\.com\/[^/]+\/[^/]+\/(?:pull|issues)\/(\d+)(?:[/?#].*)?$/i);
  if (issue) return `#${issue[1]}`;
  return url.replace(/^https?:\/\//i, "").replace(/\/$/, "");
}

function isSafeHttpUrl(url: string): boolean {
  return /^https?:\/\/\S+$/i.test(url);
}

/** Find matching closing delimiter for `**`, `__`, `~~`, `*`, `_`, skipping inline code spans. */
function findClosingDelimiter(src: string, from: number, delim: string, wordBoundary: boolean): number {
  let pos = from;
  while (pos < src.length) {
    // Skip inline code spans so delimiters inside backticks never close outer emphasis.
    if (src[pos] === "`") {
      let ticks = 1;
      while (src[pos + ticks] === "`") ticks++;
      const closeCode = src.indexOf("`".repeat(ticks), pos + ticks);
      if (closeCode !== -1) {
        pos = closeCode + ticks;
        continue;
      }
    }
    if (src[pos] === "\\") {
      pos += 2;
      continue;
    }
    if (src.startsWith(delim, pos)) {
      const prev = src[pos - 1];
      const next = src[pos + delim.length];
      // For single `*` don't match inside `**`.
      if (delim === "*" && (prev === "*" || next === "*")) {
        pos += 1;
        continue;
      }
      // Closing delimiter shouldn't be preceded by whitespace.
      if (prev && /\s/.test(prev)) {
        pos += delim.length;
        continue;
      }
      if (wordBoundary && isWordChar(next)) {
        pos += delim.length;
        continue;
      }
      if (pos > from) return pos;
    }
    pos += 1;
  }
  return -1;
}

/** Parse inline Markdown (`**bold**`, `*italic*`, `` `code` ``, `~~del~~`, `[text](url)`, bare URLs). */
export function parseInline(input: string): InlineNode[] {
  const out: InlineNode[] = [];
  let buf = "";
  const flush = () => {
    if (buf) {
      out.push({ kind: "text", text: buf });
      buf = "";
    }
  };

  let i = 0;
  while (i < input.length) {
    const ch = input[i];

    // Backslash escape for Markdown punctuation.
    if (ch === "\\" && i + 1 < input.length && /[\\`*_{}[\]()#+\-.!~|]/.test(input[i + 1])) {
      buf += input[i + 1];
      i += 2;
      continue;
    }

    // Inline code: one or more backticks.
    if (ch === "`") {
      let ticks = 1;
      while (input[i + ticks] === "`") ticks++;
      const fence = "`".repeat(ticks);
      const close = input.indexOf(fence, i + ticks);
      if (close !== -1) {
        flush();
        let code = input.slice(i + ticks, close);
        // CommonMark: strip one single leading & trailing space when both present and non-blank.
        if (code.length >= 2 && code.startsWith(" ") && code.endsWith(" ") && code.trim().length > 0) {
          code = code.slice(1, -1);
        }
        out.push({ kind: "code", text: code });
        i = close + ticks;
        continue;
      }
    }

    // Markdown link: [label](https://...)
    if (ch === "[") {
      const closeBracket = input.indexOf("]", i + 1);
      if (closeBracket !== -1 && input[closeBracket + 1] === "(") {
        let depth = 1;
        let j = closeBracket + 2;
        while (j < input.length && depth > 0) {
          if (input[j] === "(") depth++;
          else if (input[j] === ")") depth--;
          j++;
        }
        if (depth === 0) {
          const label = input.slice(i + 1, closeBracket).trim();
          const href = input.slice(closeBracket + 2, j - 1).trim();
          if (label && isSafeHttpUrl(href)) {
            flush();
            out.push({ kind: "link", children: parseInline(label), href });
            i = j;
            continue;
          }
        }
      }
    }

    // Bare HTTP(S) URL.
    if (
      (ch === "h" || ch === "H") &&
      (i === 0 || !isWordChar(input[i - 1])) &&
      /^https?:\/\//i.test(input.slice(i))
    ) {
      let end = i;
      while (end < input.length && !/[\s<>[\]"]/.test(input[end])) end++;
      let raw = input.slice(i, end);
      // Trim trailing sentence punctuation while preserving balanced parentheses in URLs.
      while (raw.length > 0) {
        const last = raw[raw.length - 1];
        if (/[.,;:!?]/.test(last)) {
          raw = raw.slice(0, -1);
        } else if (last === ")") {
          const opens = (raw.match(/\(/g) ?? []).length;
          const closes = (raw.match(/\)/g) ?? []).length;
          if (closes > opens) raw = raw.slice(0, -1);
          else break;
        } else {
          break;
        }
      }
      if (isSafeHttpUrl(raw)) {
        flush();
        out.push({ kind: "link", children: [{ kind: "text", text: formatUrlLabel(raw) }], href: raw });
        i += raw.length;
        continue;
      }
    }

    // Bold: **text** or __text__
    if ((ch === "*" && input[i + 1] === "*") || (ch === "_" && input[i + 1] === "_")) {
      const delim = ch + ch;
      const wordBoundary = ch === "_";
      const prev = i > 0 ? input[i - 1] : undefined;
      const next = input[i + 2];
      if ((!wordBoundary || !isWordChar(prev)) && next && !/\s/.test(next)) {
        const close = findClosingDelimiter(input, i + 2, delim, wordBoundary);
        if (close !== -1) {
          flush();
          out.push({ kind: "strong", children: parseInline(input.slice(i + 2, close)) });
          i = close + 2;
          continue;
        }
      }
    }

    // Strikethrough: ~~text~~
    if (ch === "~" && input[i + 1] === "~" && input[i + 2] && !/\s/.test(input[i + 2])) {
      const close = findClosingDelimiter(input, i + 2, "~~", false);
      if (close !== -1) {
        flush();
        out.push({ kind: "del", children: parseInline(input.slice(i + 2, close)) });
        i = close + 2;
        continue;
      }
    }

    // Italic: *text* or _text_ (never inside snake_case identifiers like gliide_0.16.3_x64).
    if (ch === "*" || ch === "_") {
      const wordBoundary = ch === "_";
      const prev = i > 0 ? input[i - 1] : undefined;
      const next = input[i + 1];
      if ((!wordBoundary || !isWordChar(prev)) && next && next !== ch && !/\s/.test(next)) {
        const close = findClosingDelimiter(input, i + 1, ch, wordBoundary);
        if (close !== -1) {
          flush();
          out.push({ kind: "em", children: parseInline(input.slice(i + 1, close)) });
          i = close + 1;
          continue;
        }
      }
    }

    buf += ch;
    i++;
  }

  flush();
  return out;
}

/** Plain text of inline nodes (for checking redundant headings). */
function plainText(nodes: InlineNode[]): string {
  let out = "";
  for (const n of nodes) {
    if (n.kind === "text" || n.kind === "code") out += n.text;
    else out += plainText(n.children);
  }
  return out;
}

/** Capitalize the first character of plain prose after a colon lead, leaving code/URLs untouched. */
function capProseStart(rest: string): string {
  if (/^[a-z]/.test(rest) && !/^https?:\/\//i.test(rest)) {
    return rest.charAt(0).toUpperCase() + rest.slice(1);
  }
  return rest;
}

/** Split a list item into an optional title lead + body, handling both `**Lead:** rest` and `Lead: rest`. */
function parseListItem(raw: string, index: number): ReleaseChange {
  // 1. Explicit Markdown bold lead: `**Lead:** rest` or `**Lead**: rest`
  const boldColonIn = raw.match(/^\*\*((?:(?!\*\*).)+?):\*\*\s+([\s\S]+)$/);
  const boldColonOut = boldColonIn ? null : raw.match(/^\*\*((?:(?!\*\*).)+?)\*\*:\s+([\s\S]+)$/);
  const boldMatch = boldColonIn ?? boldColonOut;
  if (boldMatch) {
    const leadRaw = boldMatch[1].trim();
    const restRaw = boldMatch[2].trim();
    if (leadRaw.length > 0 && leadRaw.length <= BOLD_LEAD_MAX && restRaw.length > 0) {
      return {
        lead: parseInline(leadRaw),
        body: parseInline(capProseStart(restRaw)),
        index,
      };
    }
  }

  // 2. Plain short lead before `: ` (skip when colon is inside code/links/URLs).
  const at = raw.indexOf(": ");
  if (at > 0 && at <= PLAIN_LEAD_MAX) {
    const leadRaw = raw.slice(0, at);
    const restRaw = raw.slice(at + 2).trim();
    const hasUnbalancedTicks = (leadRaw.match(/`/g) ?? []).length % 2 === 1;
    const hasOpenBracket = leadRaw.includes("[") && !leadRaw.includes("]");
    const isUrlScheme = /^https?$/i.test(leadRaw.trim());
    if (!hasUnbalancedTicks && !hasOpenBracket && !isUrlScheme && restRaw.length > 0) {
      return {
        lead: parseInline(leadRaw),
        body: parseInline(capProseStart(restRaw)),
        index,
      };
    }
  }

  return { lead: null, body: parseInline(raw), index };
}

/** Split a single plain prose paragraph into sentences (no lookbehind for older WebKit). */
function splitSentences(line: string): string[] {
  return line
    .replace(/([.!?])\s+(?=[A-Z0-9“"(])/g, "$1\n")
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean);
}

/** Parse release notes (Markdown or plain text) into structured blocks for `ReleaseNotes`. */
export function parseReleaseNotes(notes: string): ParsedReleaseNotes {
  const normalized = notes.replace(/\r\n?/g, "\n").trim();
  if (!normalized) return { blocks: [], count: 0 };

  const rawLines = normalized.split("\n");
  const hasMarkdownStructure = rawLines.some(
    (l) => HEADING_RE.test(l) || LIST_ITEM_RE.test(l) || FENCE_RE.test(l) || QUOTE_RE.test(l) || HR_RE.test(l),
  );

  // Backwards-compatible plain-text mode: no Markdown headings/lists/quotes/fences.
  // One paragraph becomes a list of sentences; multiple lines become list items.
  if (!hasMarkdownStructure) {
    const nonEmpty = rawLines.map((l) => l.trim()).filter(Boolean);
    const items = nonEmpty.length > 1 ? nonEmpty : nonEmpty.flatMap(splitSentences);
    return {
      blocks: [
        {
          kind: "list",
          items: items.map((text, idx) => parseListItem(text, idx)),
        },
      ],
      count: items.length,
    };
  }

  // Raw block pass (before assigning foldable entry indices and stripping redundant title).
  type RawBlock =
    | { kind: "heading"; text: InlineNode[]; level: number }
    | { kind: "list"; items: string[] }
    | { kind: "paragraph"; text: string }
    | { kind: "quote"; text: string }
    | { kind: "code"; text: string };

  const rawBlocks: RawBlock[] = [];
  let i = 0;

  while (i < rawLines.length) {
    const line = rawLines[i];
    if (!line.trim()) {
      i++;
      continue;
    }

    // Horizontal rule: omit silently (spacing separates sections cleanly).
    if (HR_RE.test(line)) {
      i++;
      continue;
    }

    // Fenced code block.
    const fence = line.match(FENCE_RE);
    if (fence) {
      const marker = fence[1][0];
      const len = fence[1].length;
      const codeLines: string[] = [];
      i++;
      while (i < rawLines.length) {
        const closeRe = new RegExp(`^\\s*${marker}{${len},}\\s*$`);
        if (closeRe.test(rawLines[i])) {
          i++;
          break;
        }
        codeLines.push(rawLines[i]);
        i++;
      }
      const text = codeLines.join("\n").trimEnd();
      if (text) rawBlocks.push({ kind: "code", text });
      continue;
    }

    // Heading.
    const heading = line.match(HEADING_RE);
    if (heading) {
      rawBlocks.push({ kind: "heading", level: heading[1].length, text: parseInline(heading[2].trim()) });
      i++;
      continue;
    }

    // Blockquote.
    const quote = line.match(QUOTE_RE);
    if (quote) {
      const parts: string[] = [];
      while (i < rawLines.length) {
        const q = rawLines[i].match(QUOTE_RE);
        if (!q) break;
        if (q[1].trim()) parts.push(q[1].trim());
        i++;
      }
      if (parts.length) rawBlocks.push({ kind: "quote", text: parts.join(" ") });
      continue;
    }

    // List (unordered or ordered).
    const item = line.match(LIST_ITEM_RE);
    if (item) {
      const items: string[] = [];
      while (i < rawLines.length) {
        const m = rawLines[i].match(LIST_ITEM_RE);
        if (m) {
          items.push(m[1].trim());
          i++;
          // Indented continuation lines belong to this list item.
          while (
            i < rawLines.length &&
            /^\s{2,}\S/.test(rawLines[i]) &&
            !LIST_ITEM_RE.test(rawLines[i]) &&
            !HEADING_RE.test(rawLines[i]) &&
            !FENCE_RE.test(rawLines[i]) &&
            !QUOTE_RE.test(rawLines[i]) &&
            !HR_RE.test(rawLines[i])
          ) {
            items[items.length - 1] += " " + rawLines[i].trim();
            i++;
          }
        } else {
          break;
        }
      }
      if (items.length) rawBlocks.push({ kind: "list", items });
      continue;
    }

    // Paragraph: consecutive plain lines until blank line or another block opener.
    const para: string[] = [];
    while (
      i < rawLines.length &&
      rawLines[i].trim() &&
      !HEADING_RE.test(rawLines[i]) &&
      !LIST_ITEM_RE.test(rawLines[i]) &&
      !FENCE_RE.test(rawLines[i]) &&
      !QUOTE_RE.test(rawLines[i]) &&
      !HR_RE.test(rawLines[i])
    ) {
      para.push(rawLines[i].trim());
      i++;
    }
    if (para.length) rawBlocks.push({ kind: "paragraph", text: para.join(" ") });
  }

  // Drop a redundant leading H1/H2 title ("## What's New in Gliide 0.16.3") when content follows.
  if (
    rawBlocks.length > 1 &&
    rawBlocks[0].kind === "heading" &&
    rawBlocks[0].level <= 2 &&
    REDUNDANT_TITLE_RE.test(plainText(rawBlocks[0].text).trim())
  ) {
    rawBlocks.shift();
  }

  // Assign sequential entry indices for folding; headings inherit the index of the next content entry.
  const blocks: ReleaseBlock[] = [];
  let count = 0;
  for (const rb of rawBlocks) {
    if (rb.kind === "heading") {
      blocks.push({ kind: "heading", level: rb.level, text: rb.text, firstIndex: count });
    } else if (rb.kind === "list") {
      const items = rb.items.map((raw) => parseListItem(raw, count++));
      blocks.push({ kind: "list", items });
    } else if (rb.kind === "paragraph") {
      blocks.push({ kind: "paragraph", content: parseInline(rb.text), index: count++ });
    } else if (rb.kind === "quote") {
      blocks.push({ kind: "quote", content: parseInline(rb.text), index: count++ });
    } else {
      blocks.push({ kind: "code", text: rb.text, index: count++ });
    }
  }

  // Drop trailing orphan headings with no following content.
  while (blocks.length > 0 && blocks[blocks.length - 1].kind === "heading") {
    blocks.pop();
  }

  return { blocks, count };
}

/** Count of foldable entries in release notes (used by `WhatsNew` for its "Show n more" toggle). */
export function releaseChangeCount(notes: string): number {
  return parseReleaseNotes(notes).count;
}
