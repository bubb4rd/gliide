const ZERO_WIDTH_RE = /[\u200B-\u200D\uFEFF\u00AD]/g;
const BULLET_LINE_RE = /^[\u2022\u00B7\u25AA\u25AB\u2023\u25E6\u25CF\u25CB\u25A0\u25A1\u2756\u27A4\u27A2\u2043\u2219\u25B8\u25BA*]\s+/;
const DASH_BULLET_RE = /^[\u2013\u2014-]\s+/;

/**
 * Normalizes raw DOM or selection job posting text into clean, readable plain text
 * suitable for pasting directly into gliide or notes.
 */
export function normalizeJobText(raw: string): string {
  if (!raw) return "";

  const normalized = raw
    .replace(/\r\n?/g, "\n")
    .replace(/\u00A0/g, " ")
    .replace(ZERO_WIDTH_RE, "");

  const lines = normalized.split("\n");
  const out: string[] = [];
  let consecutiveBlanks = 0;

  for (const originalLine of lines) {
    // Collapse runs of spaces/tabs within a line, then trim.
    let line = originalLine.replace(/[ \t]+/g, " ").trim();

    if (!line) {
      if (out.length > 0 && consecutiveBlanks === 0) {
        out.push("");
        consecutiveBlanks = 1;
      }
      continue;
    }

    consecutiveBlanks = 0;

    if (BULLET_LINE_RE.test(line)) {
      line = line.replace(BULLET_LINE_RE, "- ");
    } else if (DASH_BULLET_RE.test(line)) {
      line = line.replace(DASH_BULLET_RE, "- ");
    }

    out.push(line);
  }

  // Trim trailing blank lines.
  while (out.length > 0 && out[out.length - 1] === "") {
    out.pop();
  }

  return out.join("\n");
}

export interface FormatCopyOptions {
  text: string;
  title?: string | null;
  company?: string | null;
  url?: string | null;
  isSelection?: boolean;
}

/**
 * Formats extracted job text for Mode A (Copy text).
 * Selections are cleaned as-is without injecting extra header lines.
 * Full-page or JSON-LD captures prepend missing title/company headers when helpful.
 */
export function formatCopyText(options: FormatCopyOptions): string {
  const body = normalizeJobText(options.text);
  if (!body) return "";

  if (options.isSelection) {
    return body;
  }

  const headSample = body.slice(0, 260).toLowerCase();
  const headerLines: string[] = [];

  const title = options.title?.trim() ?? "";
  const company = options.company?.trim() ?? "";

  if (title && !headSample.includes(title.toLowerCase())) {
    headerLines.push(title);
  }
  if (
    company &&
    company.toLowerCase() !== title.toLowerCase() &&
    !headSample.includes(company.toLowerCase())
  ) {
    headerLines.push(company);
  }

  if (headerLines.length === 0) {
    return body;
  }

  return `${headerLines.join("\n")}\n\n${body}`;
}

/**
 * Formats character counts with locale separators (e.g., 4,280 chars).
 */
export function formatCharCount(count: number): string {
  const safe = Math.max(0, Math.round(count));
  return `${safe.toLocaleString("en-US")} chars`;
}
