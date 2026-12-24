import type {
  CaptureSourceKind,
  ClipMeta,
  ClipPayload,
  ClipTarget,
  ExtractedCapture,
  ProfileClipPayload,
} from "./types";

const RESTRICTED_HOSTS = [
  "chrome.google.com",
  "chromewebstore.google.com",
  "addons.mozilla.org",
  "microsoftedge.microsoft.com",
];

/**
 * Returns true if the URL cannot be scripted by a WebExtension (browser internal pages,
 * extension stores, local file/data URLs, etc.).
 */
export function isRestrictedUrl(url: string | undefined | null): boolean {
  if (!url) return true;
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return true;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return true;
  }
  const host = parsed.hostname.toLowerCase();
  if (host === "chrome.google.com" && parsed.pathname.startsWith("/webstore")) {
    return true;
  }
  if (RESTRICTED_HOSTS.includes(host) && host !== "chrome.google.com") {
    return true;
  }
  return false;
}

/**
 * Self-contained DOM extraction function designed to be injected directly via
 * `browser.scripting.executeScript({ target: { tabId }, func: extractJobFromPage })`.
 *
 * IMPORTANT: Do NOT reference any module-level variables, imports, or helpers inside
 * this function body. `executeScript` serializes only `extractJobFromPage.toString()`.
 */
export function extractJobFromPage(): ExtractedCapture {
  const MIN_SELECTION_CHARS = 80;
  const MIN_JSONLD_DESC_CHARS = 400;
  const MIN_CONTAINER_CHARS = 150;
  const MAX_HTML_BYTES = 512 * 1024;
  const MAX_TEXT_BYTES = 128 * 1024;
  const MAX_JSONLD_ITEM_BYTES = 256 * 1024;
  const MAX_JSONLD_TOTAL_BYTES = 512 * 1024;

  const BOARD_DOMAINS = [
    "linkedin.com",
    "indeed.com",
    "glassdoor.com",
    "glassdoor.co.uk",
    "glassdoor.ca",
    "myworkdayjobs.com",
    "myworkdaysite.com",
    "workday.com",
    "greenhouse.io",
    "lever.co",
    "ashbyhq.com",
    "joinhandshake.com",
    "smartrecruiters.com",
    "workable.com",
    "recruitee.com",
    "ziprecruiter.com",
    "monster.com",
    "dice.com",
    "wellfound.com",
    "builtin.com",
  ];

  const BOARD_SITE_NAMES = new Set([
    "linkedin",
    "indeed",
    "indeed.com",
    "glassdoor",
    "workday",
    "greenhouse",
    "lever",
    "ashby",
    "handshake",
    "smartrecruiters",
    "workable",
    "recruitee",
    "ziprecruiter",
    "monster",
    "dice",
    "wellfound",
    "built in",
  ]);

  const STRIP_SELECTOR =
    'script, style, noscript, svg, nav, footer, aside, form, [aria-hidden="true"]';

  const BLOCK_TAGS = new Set([
    "ADDRESS",
    "ARTICLE",
    "BLOCKQUOTE",
    "DD",
    "DIV",
    "DL",
    "DT",
    "FIELDSET",
    "FIGCAPTION",
    "FIGURE",
    "H1",
    "H2",
    "H3",
    "H4",
    "H5",
    "H6",
    "HEADER",
    "HR",
    "LI",
    "MAIN",
    "OL",
    "P",
    "PRE",
    "SECTION",
    "TABLE",
    "TBODY",
    "TD",
    "TH",
    "THEAD",
    "TR",
    "UL",
  ]);

  function capUtf8(input: string, maxBytes: number): string {
    if (!input) return "";
    const encoder = new TextEncoder();
    const encoded = encoder.encode(input);
    if (encoded.byteLength <= maxBytes) return input;

    let low = 0;
    let high = Math.min(input.length, maxBytes);
    while (low < high) {
      const mid = Math.ceil((low + high) / 2);
      if (encoder.encode(input.slice(0, mid)).byteLength <= maxBytes) {
        low = mid;
      } else {
        high = mid - 1;
      }
    }
    let end = low;
    if (end > 0) {
      const lastCode = input.charCodeAt(end - 1);
      if (lastCode >= 0xd800 && lastCode <= 0xdbff) {
        end -= 1;
      }
    }
    return input.slice(0, end);
  }

  function normalizeText(raw: string): string {
    if (!raw) return "";
    const cleaned = raw
      .replace(/\r\n?/g, "\n")
      .replace(/\u00A0/g, " ")
      .replace(/[\u200B-\u200D\uFEFF\u00AD]/g, "");

    const bulletRe =
      /^[\u2022\u00B7\u25AA\u25AB\u2023\u25E6\u25CF\u25CB\u25A0\u25A1\u2756\u27A4\u27A2\u2043\u2219\u25B8\u25BA*]\s+/;
    const dashBulletRe = /^[\u2013\u2014-]\s+/;

    const lines = cleaned.split("\n");
    const out: string[] = [];
    let blankCount = 0;

    for (const rawLine of lines) {
      let line = rawLine.replace(/[ \t]+/g, " ").trim();
      if (!line) {
        if (out.length > 0 && blankCount === 0) {
          out.push("");
          blankCount = 1;
        }
        continue;
      }
      blankCount = 0;
      if (bulletRe.test(line)) {
        line = line.replace(bulletRe, "- ");
      } else if (dashBulletRe.test(line)) {
        line = line.replace(dashBulletRe, "- ");
      }
      out.push(line);
    }

    while (out.length > 0 && out[out.length - 1] === "") {
      out.pop();
    }
    return out.join("\n");
  }

  function nodeToText(root: Node): string {
    const chunks: string[] = [];

    function walk(node: Node): void {
      if (node.nodeType === Node.TEXT_NODE) {
        const text = node.nodeValue ?? "";
        if (text) chunks.push(text);
        return;
      }
      if (node.nodeType === Node.DOCUMENT_FRAGMENT_NODE) {
        for (let child = node.firstChild; child; child = child.nextSibling) {
          walk(child);
        }
        return;
      }
      if (node.nodeType !== Node.ELEMENT_NODE) return;

      const el = node as Element;
      const tag = el.tagName.toUpperCase();

      if (
        tag === "SCRIPT" ||
        tag === "STYLE" ||
        tag === "NOSCRIPT" ||
        tag === "SVG"
      ) {
        return;
      }
      if (el.hasAttribute("hidden")) return;
      if (el.getAttribute("aria-hidden") === "true") return;

      if (tag === "BR") {
        chunks.push("\n");
        return;
      }

      const isBlock = BLOCK_TAGS.has(tag);
      if (isBlock) {
        chunks.push("\n");
      }
      if (tag === "LI") {
        chunks.push("- ");
      }

      for (let child = el.firstChild; child; child = child.nextSibling) {
        walk(child);
      }

      if (isBlock) {
        chunks.push("\n");
      }
    }

    walk(root);
    return normalizeText(chunks.join(""));
  }

  function htmlStringToText(html: string): string {
    if (!html) return "";
    // Decode double-encoded entities if the JSON-LD description contains &lt;p&gt; etc.
    let candidate = html;
    if (!/<[a-z][\s\S]*>/i.test(candidate) && /&lt;[a-z]/i.test(candidate)) {
      const dec = document.createElement("textarea");
      dec.innerHTML = candidate;
      candidate = dec.value;
    }
    const tpl = document.createElement("template");
    tpl.innerHTML = candidate;
    return nodeToText(tpl.content);
  }

  function resolveHttpUrl(raw: string | null | undefined): string | null {
    if (!raw) return null;
    const trimmed = raw.trim();
    if (!trimmed) return null;
    try {
      const parsed = new URL(trimmed, window.location.href);
      if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        return parsed.toString();
      }
    } catch {
      return null;
    }
    return null;
  }

  function hostMatches(hostname: string, domain: string): boolean {
    const h = hostname.toLowerCase();
    return h === domain || h.endsWith(`.${domain}`);
  }

  function isBoardHostname(hostname: string): boolean {
    for (const domain of BOARD_DOMAINS) {
      if (hostMatches(hostname, domain)) return true;
    }
    return false;
  }

  function isBoardBrandAssetUrl(urlStr: string): boolean {
    let parsed: URL;
    try {
      parsed = new URL(urlStr);
    } catch {
      return true;
    }
    const host = parsed.hostname.toLowerCase();
    const path = parsed.pathname.toLowerCase();

    // LinkedIn company logos live on media.licdn.com; static.licdn.com holds LinkedIn UI chrome.
    if (host.endsWith("licdn.com")) {
      return !host.startsWith("media.");
    }
    if (
      hostMatches(host, "linkedin.com") ||
      hostMatches(host, "indeed.com") ||
      hostMatches(host, "glassdoor.com") ||
      hostMatches(host, "glassdoor.co.uk") ||
      hostMatches(host, "glassdoor.ca") ||
      hostMatches(host, "myworkdayjobs.com") ||
      hostMatches(host, "workday.com") ||
      hostMatches(host, "greenhouse.io") ||
      hostMatches(host, "lever.co") ||
      hostMatches(host, "ashbyhq.com") ||
      hostMatches(host, "joinhandshake.com") ||
      hostMatches(host, "smartrecruiters.com") ||
      hostMatches(host, "workable.com")
    ) {
      // Allow uploaded company logos hosted under obvious logo/company paths on ATS CDNs.
      if (/company|logo|avatar|employer|org/i.test(path) && !/favicon|apple-touch|og-default/i.test(path)) {
        return false;
      }
      return true;
    }
    return false;
  }

  function findJobPostingObject(node: unknown): Record<string, unknown> | null {
    if (!node || typeof node !== "object") return null;
    if (Array.isArray(node)) {
      for (const item of node) {
        const found = findJobPostingObject(item);
        if (found) return found;
      }
      return null;
    }
    const obj = node as Record<string, unknown>;
    const rawType = obj["@type"];
    if (typeof rawType === "string" && rawType.toLowerCase() === "jobposting") {
      return obj;
    }
    if (
      Array.isArray(rawType) &&
      rawType.some((t) => typeof t === "string" && t.toLowerCase() === "jobposting")
    ) {
      return obj;
    }
    if (Array.isArray(obj["@graph"])) {
      const found = findJobPostingObject(obj["@graph"]);
      if (found) return found;
    }
    return null;
  }

  function cleanTitleSuffix(raw: string | null): string | null {
    if (!raw) return null;
    const cleaned = raw
      .replace(/\s*[|\-–—]\s*(LinkedIn|Indeed(\.com)?|Glassdoor|Greenhouse|Lever|Ashby|Workday|Handshake|SmartRecruiters|Workable)\s*$/i, "")
      .trim();
    return cleaned || raw.trim() || null;
  }

  function readMetaContent(names: string[]): string | null {
    for (const name of names) {
      const el =
        document.querySelector(`meta[property="${name}"]`) ??
        document.querySelector(`meta[name="${name}"]`);
      const content = el?.getAttribute("content")?.trim();
      if (content) return content;
    }
    return null;
  }

  // 1. User selection (wins if >= 80 chars)
  const rawSelection = window.getSelection?.()?.toString().trim() ?? "";
  const selectedText =
    rawSelection.length >= MIN_SELECTION_CHARS
      ? capUtf8(rawSelection, MAX_TEXT_BYTES)
      : null;

  // 2. JSON-LD harvest
  const jsonLd: string[] = [];
  let jsonLdTotalBytes = 0;
  let jsonLdTitle: string | null = null;
  let jsonLdCompany: string | null = null;
  let jsonLdLogo: string | null = null;
  let jsonLdDescriptionText = "";

  const ldScripts = document.querySelectorAll('script[type*="ld+json" i]');
  const encoder = new TextEncoder();

  for (const script of Array.from(ldScripts)) {
    const raw = script.textContent?.trim();
    if (!raw || !/JobPosting/i.test(raw)) continue;

    let parsedPosting: Record<string, unknown> | null = null;
    try {
      const parsed = JSON.parse(raw);
      parsedPosting = findJobPostingObject(parsed);
    } catch {
      // Still include raw string if it literally contains JobPosting so Rust can attempt recovery.
    }

    const bytes = encoder.encode(raw).byteLength;
    if (bytes <= MAX_JSONLD_ITEM_BYTES && jsonLdTotalBytes + bytes <= MAX_JSONLD_TOTAL_BYTES) {
      jsonLd.push(raw);
      jsonLdTotalBytes += bytes;
    }

    if (parsedPosting) {
      if (!jsonLdTitle && typeof parsedPosting.title === "string" && parsedPosting.title.trim()) {
        jsonLdTitle = parsedPosting.title.trim();
      }
      const org = parsedPosting.hiringOrganization;
      if (org && typeof org === "object" && !Array.isArray(org)) {
        const orgObj = org as Record<string, unknown>;
        if (!jsonLdCompany && typeof orgObj.name === "string" && orgObj.name.trim()) {
          jsonLdCompany = orgObj.name.trim();
        }
        if (!jsonLdLogo) {
          if (typeof orgObj.logo === "string") {
            jsonLdLogo = resolveHttpUrl(orgObj.logo);
          } else if (orgObj.logo && typeof orgObj.logo === "object") {
            const logoObj = orgObj.logo as Record<string, unknown>;
            if (typeof logoObj.url === "string") {
              jsonLdLogo = resolveHttpUrl(logoObj.url);
            }
          }
        }
      }
      if (
        !jsonLdDescriptionText &&
        typeof parsedPosting.description === "string" &&
        parsedPosting.description.trim()
      ) {
        jsonLdDescriptionText = htmlStringToText(parsedPosting.description);
      }
    }
  }

  // 3. Split-pane aware container selection
  const hostname = window.location.hostname.toLowerCase();
  const displayHostname = hostname.replace(/^www\./, "");

  const siteSelectors: string[] = [];
  if (hostMatches(hostname, "linkedin.com")) {
    siteSelectors.push(
      ".jobs-search__job-details",
      ".jobs-search__job-details--wrapper",
      ".job-view-layout",
      ".jobs-details__main-content",
      "#job-details",
    );
  } else if (hostMatches(hostname, "indeed.com")) {
    siteSelectors.push(
      ".jobsearch-ViewJobLayout--embedded",
      ".jobsearch-JobComponent",
      "[data-testid='jobsearch-ViewJobLayout']",
      "#jobDescriptionText",
    );
  } else if (
    hostMatches(hostname, "glassdoor.com") ||
    hostMatches(hostname, "glassdoor.co.uk") ||
    hostMatches(hostname, "glassdoor.ca")
  ) {
    siteSelectors.push(
      '[data-test="job-details"]',
      '[class*="JobDetails_jobDetailsContainer"]',
      '[class*="JobDetails_jobDescription"]',
      "#JDCol",
    );
  } else if (
    hostMatches(hostname, "myworkdayjobs.com") ||
    hostMatches(hostname, "myworkdaysite.com") ||
    hostMatches(hostname, "workday.com")
  ) {
    siteSelectors.push(
      '[data-automation-id="jobPostingPage"]',
      '[data-automation-id="jobPostingDescription"]',
    );
  } else if (hostMatches(hostname, "greenhouse.io")) {
    siteSelectors.push("#content", "#app_body", ".job-post");
  } else if (hostMatches(hostname, "lever.co")) {
    siteSelectors.push(".posting-page", ".section-wrapper.page-full-width");
  } else if (hostMatches(hostname, "ashbyhq.com")) {
    siteSelectors.push(
      '[data-testid="job-description"]',
      ".ashby-job-posting-brief-description",
      "main",
    );
  } else if (hostMatches(hostname, "joinhandshake.com")) {
    siteSelectors.push(
      '[data-hook="job-details"]',
      '[data-testid="job-details"]',
      "main",
    );
  } else if (hostMatches(hostname, "smartrecruiters.com")) {
    siteSelectors.push(".job-sections", '[class*="job-ad"]', "main");
  } else if (hostMatches(hostname, "workable.com")) {
    siteSelectors.push(
      '[data-ui="job-description"]',
      '[data-ui="job-breakdown"]',
      "main",
    );
  }

  const detailSelectors = [
    '[data-automation-id="jobPostingPage"]',
    '[data-automation-id="jobPostingDescription"]',
    '[data-testid="job-description"]',
    '[data-test="job-details"]',
    "#jobDescriptionText",
    "#job-details",
    ".posting-page",
  ];

  const fallbackSelectors = ["main", '[role="main"]', "article"];
  const orderedSelectors = [...siteSelectors, ...detailSelectors, ...fallbackSelectors];

  function cleanClone(el: Element): { html: string; text: string } {
    const clone = el.cloneNode(true) as Element;
    for (const node of Array.from(clone.querySelectorAll(STRIP_SELECTOR))) {
      node.remove();
    }
    const html = capUtf8(clone.innerHTML.trim(), MAX_HTML_BYTES);
    const text = capUtf8(nodeToText(clone), MAX_TEXT_BYTES);
    return { html, text };
  }

  let chosenEl: Element | null = null;
  let chosenResult: { html: string; text: string } | null = null;
  let bestFallbackEl: Element | null = null;
  let bestFallbackResult: { html: string; text: string } | null = null;

  const seen = new Set<Element>();
  for (const selector of orderedSelectors) {
    let matches: NodeListOf<Element>;
    try {
      matches = document.querySelectorAll(selector);
    } catch {
      continue;
    }
    for (const el of Array.from(matches)) {
      if (seen.has(el)) continue;
      seen.add(el);
      const result = cleanClone(el);
      if (result.text.length >= MIN_CONTAINER_CHARS) {
        chosenEl = el;
        chosenResult = result;
        break;
      }
      if (
        result.text.length > 0 &&
        (!bestFallbackResult || result.text.length > bestFallbackResult.text.length)
      ) {
        bestFallbackEl = el;
        bestFallbackResult = result;
      }
    }
    if (chosenEl) break;
  }

  if (!chosenEl) {
    if (bestFallbackEl && bestFallbackResult && bestFallbackResult.text.length > 0) {
      chosenEl = bestFallbackEl;
      chosenResult = bestFallbackResult;
    } else if (document.body) {
      chosenEl = document.body;
      chosenResult = cleanClone(document.body);
    }
  }

  const mainHtml = chosenResult?.html ? chosenResult.html : null;
  const mainText = chosenResult?.text ? chosenResult.text : null;

  // 4. Metadata & Logo
  const canonicalHref =
    document.querySelector('link[rel="canonical"]')?.getAttribute("href") ?? null;
  const canonicalUrl = resolveHttpUrl(canonicalHref);
  const pageTitle = document.title?.trim() || null;

  const ogTitle = readMetaContent(["og:title"]);
  const ogSiteName = readMetaContent(["og:site_name"]);
  const ogUrl = resolveHttpUrl(readMetaContent(["og:url"]));

  const meta: ClipMeta | null =
    ogTitle || ogSiteName || ogUrl ? { ogTitle, ogSiteName, ogUrl } : null;

  function pickLogoUrl(): string | null {
    if (jsonLdLogo && !isBoardBrandAssetUrl(jsonLdLogo)) {
      return jsonLdLogo;
    }

    const scope: ParentNode = chosenEl ?? document;
    const logoImgs = scope.querySelectorAll(
      'img[alt*="logo" i], img[class*="logo" i], img[data-testid*="logo" i], img[data-test*="logo" i]',
    );
    for (const img of Array.from(logoImgs)) {
      const src =
        img.getAttribute("src") ??
        img.getAttribute("data-delayed-url") ??
        img.getAttribute("data-src");
      const resolved = resolveHttpUrl(src);
      if (resolved && !isBoardBrandAssetUrl(resolved)) {
        return resolved;
      }
    }

    if (!isBoardHostname(hostname)) {
      const ogImg = resolveHttpUrl(readMetaContent(["og:image"]));
      if (ogImg && !isBoardBrandAssetUrl(ogImg)) {
        return ogImg;
      }
      const iconLinks = document.querySelectorAll(
        'link[rel="apple-touch-icon"], link[rel="icon"], link[rel="shortcut icon"]',
      );
      for (const link of Array.from(iconLinks)) {
        const resolved = resolveHttpUrl(link.getAttribute("href"));
        if (resolved && !isBoardBrandAssetUrl(resolved)) {
          return resolved;
        }
      }
    }

    return null;
  }

  const logoUrl = pickLogoUrl();

  // 5. Preview summary & clean copy text
  const containerH1 = chosenEl?.querySelector("h1")?.textContent?.trim() || null;
  const title =
    jsonLdTitle ??
    (containerH1 && containerH1.length <= 160 ? containerH1 : null) ??
    cleanTitleSuffix(ogTitle) ??
    cleanTitleSuffix(pageTitle);

  const cleanOgSite =
    ogSiteName && !BOARD_SITE_NAMES.has(ogSiteName.toLowerCase())
      ? ogSiteName
      : null;
  const company = jsonLdCompany ?? cleanOgSite;

  let sourceKind: CaptureSourceKind = "page";
  let copyText = "";

  if (selectedText !== null) {
    sourceKind = "selection";
    copyText = normalizeText(selectedText);
  } else if (jsonLdDescriptionText.length >= MIN_JSONLD_DESC_CHARS) {
    sourceKind = "json-ld";
    const headerLines: string[] = [];
    const headSample = jsonLdDescriptionText.slice(0, 260).toLowerCase();
    if (title && !headSample.includes(title.toLowerCase())) {
      headerLines.push(title);
    }
    if (
      company &&
      company.toLowerCase() !== (title ?? "").toLowerCase() &&
      !headSample.includes(company.toLowerCase())
    ) {
      headerLines.push(company);
    }
    copyText =
      headerLines.length > 0
        ? `${headerLines.join("\n")}\n\n${jsonLdDescriptionText}`
        : jsonLdDescriptionText;
  } else {
    // Generic containers can include unrelated listings. Offer an editable
    // draft rather than assuming the text is a single job description.
    const specific = [...siteSelectors, ...detailSelectors].some(
      (selector) => !fallbackSelectors.includes(selector) && chosenEl?.matches(selector),
    );
    sourceKind = specific ? "page" : "raw";
    const body = mainText ?? "";
    if (body) {
      const headSample = body.slice(0, 260).toLowerCase();
      const headerLines: string[] = [];
      if (title && !headSample.includes(title.toLowerCase())) {
        headerLines.push(title);
      }
      if (
        company &&
        company.toLowerCase() !== (title ?? "").toLowerCase() &&
        !headSample.includes(company.toLowerCase())
      ) {
        headerLines.push(company);
      }
      copyText =
        headerLines.length > 0 ? `${headerLines.join("\n")}\n\n${body}` : body;
    }
  }

  const payload: ClipPayload = {
    url: window.location.href,
    canonicalUrl,
    pageTitle,
    selectedText,
    jsonLd,
    mainHtml,
    mainText,
    meta,
    logoUrl,
    focusWindow: true,
  };

  // 6. Profile / social bio detection & completeness-aware extraction
  const GITHUB_RESERVED = new Set([
    "about",
    "account",
    "collections",
    "contact",
    "customer-stories",
    "enterprise",
    "events",
    "explore",
    "features",
    "issues",
    "join",
    "login",
    "marketplace",
    "new",
    "notifications",
    "organizations",
    "orgs",
    "pricing",
    "pulls",
    "search",
    "security",
    "sessions",
    "settings",
    "signup",
    "sponsors",
    "team",
    "topics",
    "trending",
  ]);
  const X_RESERVED = new Set([
    "compose",
    "explore",
    "home",
    "i",
    "intent",
    "login",
    "messages",
    "notifications",
    "search",
    "settings",
    "signup",
    "tos",
  ]);

  const pathSegs = window.location.pathname
    .split("/")
    .map((s) => s.trim())
    .filter(Boolean);

  let suggestedTarget: ClipTarget = "job";
  let profilePlatform = displayHostname;
  let profileSectionKey = "main";
  let isLinkedInProfile = false;

  if (
    hostMatches(hostname, "linkedin.com") &&
    pathSegs.length >= 2 &&
    pathSegs[0].toLowerCase() === "in"
  ) {
    suggestedTarget = "profile";
    profilePlatform = "linkedin";
    isLinkedInProfile = true;
    if (pathSegs.length >= 4 && pathSegs[2].toLowerCase() === "details") {
      profileSectionKey = `details/${pathSegs[3].toLowerCase()}`;
    }
  } else if (
    (hostname === "github.com" || hostname === "www.github.com") &&
    pathSegs.length === 1 &&
    !GITHUB_RESERVED.has(pathSegs[0].toLowerCase())
  ) {
    suggestedTarget = "profile";
    profilePlatform = "github";
    const tabParam = new URLSearchParams(window.location.search).get("tab")?.trim().toLowerCase();
    if (tabParam) profileSectionKey = tabParam;
  } else if (
    (hostname === "x.com" ||
      hostname === "www.x.com" ||
      hostname === "twitter.com" ||
      hostname === "www.twitter.com") &&
    pathSegs.length === 1 &&
    !X_RESERVED.has(pathSegs[0].toLowerCase())
  ) {
    suggestedTarget = "profile";
    profilePlatform = "x";
  } else if (
    hostname === "bsky.app" &&
    pathSegs.length >= 2 &&
    pathSegs[0].toLowerCase() === "profile"
  ) {
    suggestedTarget = "profile";
    profilePlatform = "bluesky";
  }

  function dedupeAdjacentLines(raw: string): string {
    const lines = raw.split("\n");
    const out: string[] = [];
    for (const line of lines) {
      const prev = out.length > 0 ? out[out.length - 1] : null;
      if (line !== "" && prev === line) continue;
      out.push(line);
    }
    return out.join("\n").trim();
  }

  function extractProfileDomText(root: Element): string {
    const clone = root.cloneNode(true) as Element;
    for (const node of Array.from(
      clone.querySelectorAll(
        'script, style, noscript, svg, nav, footer, aside, [role="dialog"], [role="alertdialog"]',
      ),
    )) {
      node.remove();
    }

    // LinkedIn pairs visible `<span aria-hidden="true">` with `<span class="visually-hidden">`.
    // Drop `aria-hidden="true"` only when decorative or duplicated by a visually-hidden sibling so newer
    // SDUI markup without `.visually-hidden` is never lost and classic markup never doubles text.
    for (const hiddenEl of Array.from(clone.querySelectorAll('[aria-hidden="true"]'))) {
      const text = hiddenEl.textContent?.trim() ?? "";
      if (!text) {
        hiddenEl.remove();
        continue;
      }
      const parent = hiddenEl.parentElement;
      const hasSrSibling =
        parent !== null &&
        Array.from(parent.children).some(
          (child) =>
            child !== hiddenEl &&
            (child.classList.contains("visually-hidden") ||
              child.classList.contains("sr-only")) &&
            (child.textContent?.trim().length ?? 0) > 0,
        );
      if (hasSrSibling) {
        hiddenEl.remove();
      } else {
        hiddenEl.removeAttribute("aria-hidden");
      }
    }

    return capUtf8(dedupeAdjacentLines(nodeToText(clone)), MAX_TEXT_BYTES);
  }

  const profileTruncations: string[] = [];
  const pushTruncation = (msg: string) => {
    const clean = msg.replace(/\s+/g, " ").trim();
    if (
      clean &&
      !profileTruncations.some((existing) => existing.toLowerCase() === clean.toLowerCase())
    ) {
      profileTruncations.push(clean);
    }
  };

  let profileRoot: Element | null = null;
  if (isLinkedInProfile) {
    profileRoot =
      document.querySelector("main") ??
      document.querySelector('[role="main"]') ??
      document.body;

    if (profileRoot) {
      for (const anchor of Array.from(profileRoot.querySelectorAll('a[href*="/details/"]'))) {
        const href = anchor.getAttribute("href") ?? "";
        const match = href.match(/\/details\/([a-z0-9_-]+)/i);
        const text = (anchor.textContent ?? "").replace(/\s+/g, " ").trim();
        if (match && /show all/i.test(text)) {
          const sectionSlug = match[1].toLowerCase();
          // Ignore the self-link if we are already on that exact detail page.
          if (profileSectionKey !== `details/${sectionSlug}`) {
            const label = text.replace(/\s*→\s*$/, "").trim();
            pushTruncation(`${label} (open /details/${sectionSlug}/ to send all)`);
          }
        }
      }

      let seeMoreCount = 0;
      for (const btn of Array.from(profileRoot.querySelectorAll("button, a"))) {
        const label = (btn.textContent ?? "").replace(/\s+/g, " ").trim().toLowerCase();
        if (label === "see more" || label === "…see more" || label === "...see more") {
          seeMoreCount += 1;
        }
      }
      if (seeMoreCount > 0) {
        pushTruncation(
          seeMoreCount === 1
            ? "1 description collapsed behind ‘see more’"
            : `${seeMoreCount} descriptions collapsed behind ‘see more’`,
        );
      }
    }
  } else {
    profileRoot =
      document.querySelector("main") ??
      document.querySelector('[role="main"]') ??
      chosenEl ??
      document.body;
  }

  const profileBodyText =
    selectedText !== null
      ? normalizeText(selectedText)
      : profileRoot
        ? extractProfileDomText(profileRoot)
        : (mainText ?? "");

  let profileName: string | null = null;
  if (isLinkedInProfile) {
    const h1Text = profileRoot?.querySelector("h1")?.textContent?.replace(/\s+/g, " ").trim() ?? "";
    if (profileSectionKey === "main" && h1Text && h1Text.length <= 100) {
      profileName = h1Text;
    } else if (pageTitle) {
      const stripped = pageTitle.replace(/\s*[|\-–—]\s*LinkedIn\s*$/i, "").trim();
      const parts = stripped.split("|").map((p) => p.trim()).filter(Boolean);
      const candidate = parts.length > 1 ? parts[parts.length - 1] : parts[0] ?? "";
      if (candidate && candidate.length <= 80) profileName = candidate;
    }
  } else if (profilePlatform === "github") {
    const vcardName = document.querySelector(".vcard-fullname, .p-name")?.textContent?.trim();
    const vcardUser = document.querySelector(".vcard-username, .p-nickname")?.textContent?.trim();
    profileName = vcardName || vcardUser || pathSegs[0] || null;
  } else {
    profileName = cleanTitleSuffix(ogTitle) ?? cleanTitleSuffix(pageTitle) ?? title;
  }

  const profileLabel =
    profilePlatform === "linkedin"
      ? `LinkedIn · ${profileName || pathSegs[1] || "Profile"}`
      : profilePlatform === "github"
        ? `GitHub · ${profileName || pathSegs[0] || "Profile"}`
        : profilePlatform === "x"
          ? `X · ${profileName || (pathSegs[0] ? `@${pathSegs[0]}` : "Profile")}`
          : profilePlatform === "bluesky"
            ? `Bluesky · ${profileName || pathSegs[1] || "Profile"}`
            : profileName || displayHostname;

  const profilePayload: ProfileClipPayload = {
    url: window.location.href,
    canonicalUrl,
    pageTitle,
    platform: profilePlatform,
    sectionKey: profileSectionKey,
    profileName,
    selectedText,
    text: profileBodyText || null,
    truncations: profileTruncations,
    focusWindow: true,
  };

  return {
    suggestedTarget,
    payload,
    preview: {
      title,
      company,
      hostname: displayHostname,
      charCount: copyText.length,
      sourceKind,
      copyText,
    },
    profilePayload,
    profilePreview: {
      label: profileLabel,
      platform: profilePlatform,
      sectionKey: profileSectionKey,
      hostname: displayHostname,
      charCount: profileBodyText.length,
      sourceKind: selectedText !== null ? "selection" : "page",
      truncations: profileTruncations,
      copyText: profileBodyText,
    },
  };
}
