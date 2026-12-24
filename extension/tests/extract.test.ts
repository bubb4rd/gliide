// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import { extractJobFromPage, isRestrictedUrl } from "../lib/extract";
import { MAX_HTML_BYTES, MAX_TEXT_BYTES } from "../lib/types";

function setPage(url: string, html: string): void {
  const win = window as unknown as {
    happyDOM?: { setURL(nextUrl: string): void };
  };
  win.happyDOM?.setURL(url);
  document.documentElement.innerHTML = html;
}

afterEach(() => {
  vi.restoreAllMocks();
  document.documentElement.innerHTML = "<head></head><body></body>";
});

describe("isRestrictedUrl", () => {
  it("blocks internal browser protocols and extension stores", () => {
    expect(isRestrictedUrl(undefined)).toBe(true);
    expect(isRestrictedUrl("")).toBe(true);
    expect(isRestrictedUrl("chrome://extensions")).toBe(true);
    expect(isRestrictedUrl("edge://settings")).toBe(true);
    expect(isRestrictedUrl("about:blank")).toBe(true);
    expect(isRestrictedUrl("file:///C:/resume.pdf")).toBe(true);
    expect(isRestrictedUrl("chrome-extension://abcdef/popup.html")).toBe(true);
    expect(isRestrictedUrl("moz-extension://1234/popup.html")).toBe(true);
    expect(isRestrictedUrl("https://chromewebstore.google.com/detail/xyz")).toBe(true);
    expect(isRestrictedUrl("https://chrome.google.com/webstore/detail/xyz")).toBe(true);
    expect(isRestrictedUrl("https://addons.mozilla.org/en-US/firefox/")).toBe(true);
  });

  it("allows normal http/https job URLs", () => {
    expect(isRestrictedUrl("https://www.linkedin.com/jobs/view/123456")).toBe(false);
    expect(isRestrictedUrl("https://www.indeed.com/viewjob?jk=abc123")).toBe(false);
    expect(isRestrictedUrl("http://localhost:3000/jobs/1")).toBe(false);
  });
});

describe("extractJobFromPage", () => {
  it("is 100% self-contained when serialized for scripting.executeScript", () => {
    setPage(
      "https://careers.acme.com/jobs/42",
      `
      <head><title>Systems Engineer - Acme</title></head>
      <body>
        <main>
          <h1>Systems Engineer</h1>
          <p>${"Build fast, reliable distributed storage engines in Rust and TypeScript. ".repeat(5)}</p>
        </main>
      </body>
      `,
    );

    // Simulate browser.scripting.executeScript({ func }) serialization with zero closure scope.
    const serialized = extractJobFromPage.toString();
    const standalone = new Function(`return (${serialized})();`) as () => ReturnType<
      typeof extractJobFromPage
    >;

    const result = standalone();
    expect(result.payload.url).toBe("https://careers.acme.com/jobs/42");
    expect(result.preview.title).toBe("Systems Engineer");
    expect(result.preview.charCount).toBeGreaterThan(150);
  });

  it("prefers user selection >= 80 chars while keeping JSON-LD and metadata", () => {
    const ld = JSON.stringify({
      "@context": "https://schema.org",
      "@type": "JobPosting",
      title: "Backend Engineer",
      hiringOrganization: {
        "@type": "Organization",
        name: "Acme Corp",
        logo: "https://cdn.acme.com/logo.png",
      },
      description: "<p>Full description here.</p>",
    });

    setPage(
      "https://www.indeed.com/viewjob?jk=123",
      `
      <head>
        <title>Backend Engineer - Acme Corp | Indeed.com</title>
        <link rel="canonical" href="https://www.indeed.com/viewjob?jk=123" />
        <meta property="og:title" content="Backend Engineer - Acme Corp" />
        <meta property="og:site_name" content="Indeed" />
        <script type="application/ld+json">${ld}</script>
      </head>
      <body>
        <div id="jobDescriptionText">
          <p>This is a full job description with many details about the role.</p>
        </div>
      </body>
      `,
    );

    const selected =
      "Design and scale high-throughput Rust services, collaborate across product teams, and ship reliable developer tools.";
    vi.spyOn(window, "getSelection").mockReturnValue({
      toString: () => selected,
    } as Selection);

    const capture = extractJobFromPage();
    expect(capture.preview.sourceKind).toBe("selection");
    expect(capture.payload.selectedText).toBe(selected);
    expect(capture.preview.copyText).toBe(selected);
    expect(capture.payload.jsonLd).toHaveLength(1);
    expect(capture.payload.canonicalUrl).toBe("https://www.indeed.com/viewjob?jk=123");
    expect(capture.payload.logoUrl).toBe("https://cdn.acme.com/logo.png");
    expect(capture.preview.title).toBe("Backend Engineer");
    expect(capture.preview.company).toBe("Acme Corp");
  });

  it("ignores short selections under 80 chars and uses JSON-LD JobPosting when rich", () => {
    const longDesc =
      "<p>We are looking for a Staff Frontend Engineer to own our Paper & Ink design system.</p>" +
      "<ul><li>TypeScript and Svelte 5</li><li>Accessibility and performance</li></ul>" +
      `<p>${"Work closely with designers and engineers across the product. ".repeat(8)}</p>`;

    const ld = JSON.stringify({
      "@context": "https://schema.org",
      "@graph": [
        { "@type": "WebSite", name: "Acme Careers" },
        {
          "@type": "JobPosting",
          title: "Staff Frontend Engineer",
          hiringOrganization: {
            "@type": "Organization",
            name: "Acme Labs",
            logo: { "@type": "ImageObject", url: "https://acme.example/logo.svg" },
          },
          description: longDesc,
        },
      ],
    });

    setPage(
      "https://acme.example/careers/staff-frontend",
      `
      <head>
        <title>Staff Frontend Engineer</title>
        <script type="application/ld+json">${ld}</script>
      </head>
      <body>
        <main><p>Short rendered placeholder text.</p></main>
      </body>
      `,
    );

    vi.spyOn(window, "getSelection").mockReturnValue({
      toString: () => "too short",
    } as Selection);

    const capture = extractJobFromPage();
    expect(capture.payload.selectedText).toBeNull();
    expect(capture.preview.sourceKind).toBe("json-ld");
    expect(capture.preview.title).toBe("Staff Frontend Engineer");
    expect(capture.preview.company).toBe("Acme Labs");
    expect(capture.payload.logoUrl).toBe("https://acme.example/logo.svg");
    expect(capture.preview.copyText).toContain("- TypeScript and Svelte 5");
  });

  it("selects split-pane job detail container on LinkedIn and strips chrome/noise", () => {
    setPage(
      "https://www.linkedin.com/jobs/search/?currentJobId=999",
      `
      <head>
        <title>Senior Rust Engineer | LinkedIn</title>
        <meta property="og:site_name" content="LinkedIn" />
        <link rel="icon" href="https://static.licdn.com/aero-v1/sc/h/favicon.ico" />
      </head>
      <body>
        <nav>Top navigation bar links Jobs Messaging Notifications</nav>
        <aside class="jobs-search-results-list">
          <div>Other job 1: Sales Manager</div>
          <div>Other job 2: Marketing Lead</div>
        </aside>
        <main>
          <section class="jobs-search__job-details">
            <img class="company-logo" src="https://media.licdn.com/dms/image/C4E0BAQ/company-logo_200_200/0/123" alt="Northwind logo" />
            <h1>Senior Rust Engineer</h1>
            <p>${"Build local-first desktop tooling with Tauri, Rust, and SQLite for fast workflows. ".repeat(4)}</p>
            <script>console.log("ignore me")</script>
            <style>.hidden { display: none; }</style>
            <svg><path d="M0 0h10v10z" /></svg>
            <span aria-hidden="true">Decorative noise</span>
            <form><button>Easy Apply</button></form>
            <footer>LinkedIn Corporation © 2026</footer>
          </section>
        </main>
      </body>
      `,
    );

    const capture = extractJobFromPage();
    expect(capture.preview.sourceKind).toBe("page");
    expect(capture.payload.mainText).toContain("Senior Rust Engineer");
    expect(capture.payload.mainText).toContain("local-first desktop tooling");
    expect(capture.payload.mainText).not.toContain("Sales Manager");
    expect(capture.payload.mainText).not.toContain("Top navigation bar");
    expect(capture.payload.mainText).not.toContain("ignore me");
    expect(capture.payload.mainText).not.toContain("Decorative noise");
    expect(capture.payload.mainText).not.toContain("Easy Apply");
    expect(capture.payload.mainText).not.toContain("LinkedIn Corporation");
    expect(capture.payload.mainHtml).not.toContain("<script");
    expect(capture.payload.mainHtml).not.toContain("<svg");
    // Accepts company logo from media.licdn.com, never static.licdn.com favicon.
    expect(capture.payload.logoUrl).toBe(
      "https://media.licdn.com/dms/image/C4E0BAQ/company-logo_200_200/0/123",
    );
    // Filters out generic board name "LinkedIn" as company.
    expect(capture.preview.company).toBeNull();
  });

  it("handles Workday, Greenhouse, and fallback containers cleanly", () => {
    setPage(
      "https://acme.wd5.myworkdayjobs.com/en-US/careers/job/123",
      `
      <head><title>Product Designer</title></head>
      <body>
        <div class="sidebar">Recommended jobs list that should not win</div>
        <div data-automation-id="jobPostingPage">
          <h1>Product Designer</h1>
          <div data-automation-id="jobPostingDescription">
            <p>${"Craft calm, dense, native-feeling productivity tools for desktop users. ".repeat(4)}</p>
          </div>
        </div>
      </body>
      `,
    );

    const workday = extractJobFromPage();
    expect(workday.payload.mainText).toContain("Product Designer");
    expect(workday.payload.mainText).not.toContain("Recommended jobs list");

    setPage(
      "https://boards.greenhouse.io/acme/jobs/789",
      `
      <head><title>Security Engineer</title></head>
      <body>
        <header>Greenhouse Header</header>
        <div id="content">
          <h1>Security Engineer</h1>
          <p>${"Protect local data and review cryptographic protocols across platforms. ".repeat(4)}</p>
        </div>
      </body>
      `,
    );

    const gh = extractJobFromPage();
    expect(gh.payload.mainText).toContain("Security Engineer");
    expect(gh.payload.mainText).not.toContain("Greenhouse Header");
  });

  it("flags generic page text for review when there is no job-specific container", () => {
    setPage("https://careers.example.com/jobs", `<main><h1>Careers</h1><p>${"Open jobs ".repeat(24)}</p></main>`);
    const { preview } = extractJobFromPage();
    expect(preview.sourceKind).toBe("raw");
    expect(preview.copyText).toContain("Open jobs");
  });

  it("caps mainHtml at 512 KB and mainText at 128 KB", () => {
    const hugeParagraph = "Software engineering responsibilities and qualifications. ".repeat(
      12000,
    );
    setPage(
      "https://careers.example.com/huge-job",
      `
      <head><title>Huge Job</title></head>
      <body>
        <main>
          <h1>Huge Job</h1>
          <p>${hugeParagraph}</p>
        </main>
      </body>
      `,
    );

    const capture = extractJobFromPage();
    const encoder = new TextEncoder();
    expect(capture.payload.mainHtml).not.toBeNull();
    expect(capture.payload.mainText).not.toBeNull();
    expect(encoder.encode(capture.payload.mainHtml!).byteLength).toBeLessThanOrEqual(
      MAX_HTML_BYTES,
    );
    expect(encoder.encode(capture.payload.mainText!).byteLength).toBeLessThanOrEqual(
      MAX_TEXT_BYTES,
    );
  });

  it("detects LinkedIn profiles, deduplicates visually-hidden pairs, preserves standalone aria-hidden text, and reports truncations", () => {
    setPage(
      "https://www.linkedin.com/in/jane-doe/",
      `
      <head><title>Jane Doe | LinkedIn</title></head>
      <body>
        <main>
          <section>
            <h1>Jane Doe</h1>
            <div>
              <span aria-hidden="true">Software Engineer · Rust &amp; Security</span>
              <span class="visually-hidden">Software Engineer · Rust &amp; Security</span>
            </div>
          </section>
          <section>
            <h2>About</h2>
            <p><span aria-hidden="true">Building local-first developer tools in Rust and TypeScript.</span></p>
            <button>…see more</button>
          </section>
          <section>
            <h2>Skills</h2>
            <ul><li>Rust</li><li>TypeScript</li></ul>
            <a href="/in/jane-doe/details/skills/">Show all 24 skills →</a>
          </section>
        </main>
        <aside><h2>People also viewed</h2><p>Random Recruiter</p></aside>
      </body>
      `,
    );

    const capture = extractJobFromPage();
    expect(capture.suggestedTarget).toBe("profile");
    expect(capture.profilePayload.platform).toBe("linkedin");
    expect(capture.profilePayload.sectionKey).toBe("main");
    expect(capture.profilePreview.label).toBe("LinkedIn · Jane Doe");
    // Classic aria-hidden + visually-hidden pair appears only once.
    const matches = capture.profilePreview.copyText.match(/Software Engineer · Rust & Security/g) ?? [];
    expect(matches).toHaveLength(1);
    // Standalone aria-hidden text is preserved rather than dropped.
    expect(capture.profilePreview.copyText).toContain("Building local-first developer tools");
    // Right-rail aside is excluded.
    expect(capture.profilePreview.copyText).not.toContain("People also viewed");
    // Truncations are captured cleanly.
    expect(capture.profilePreview.truncations).toEqual([
      "Show all 24 skills (open /details/skills/ to send all)",
      "1 description collapsed behind ‘see more’",
    ]);
  });

  it("extracts LinkedIn /details/skills/ sub-pages and detects GitHub profiles", () => {
    setPage(
      "https://www.linkedin.com/in/jane-doe/details/skills/",
      `
      <head><title>Skills | Jane Doe | LinkedIn</title></head>
      <body>
        <main>
          <h2>Skills</h2>
          <ul><li>Rust</li><li>TypeScript</li><li>CompTIA Security+</li><li>Docker</li></ul>
          <a href="/in/jane-doe/details/skills/">Show all 24 skills</a>
        </main>
      </body>
      `,
    );

    const skills = extractJobFromPage();
    expect(skills.suggestedTarget).toBe("profile");
    expect(skills.profilePayload.sectionKey).toBe("details/skills");
    expect(skills.profilePayload.profileName).toBe("Jane Doe");
    // Self-link on the skills detail page is not reported as a missing truncation.
    expect(skills.profilePreview.truncations).toEqual([]);

    setPage(
      "https://github.com/janedoe",
      `
      <head><title>janedoe (Jane Doe) · GitHub</title></head>
      <body>
        <main>
          <span class="p-name">Jane Doe</span>
          <span class="p-nickname">janedoe</span>
          <p>Systems developer building Rust CLI tools, SQLite engines, and Svelte apps.</p>
        </main>
      </body>
      `,
    );

    const gh = extractJobFromPage();
    expect(gh.suggestedTarget).toBe("profile");
    expect(gh.profilePayload.platform).toBe("github");
    expect(gh.profilePreview.label).toBe("GitHub · Jane Doe");
  });
});
