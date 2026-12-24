# Changelog

## 0.17.0

- GitHub Sync now syncs user-uploaded company logos, fetched logos for your synced postings and applications, and removed-logo choices (`logos/index.json` + image files) with automatic three-way merge and instant UI refresh across devices.
- Company logos now backfill automatically in the background for saved postings, applications, employer homepages, and browser-clipped postings (including LinkedIn clips once Extract discovers the company name).
- GitHub Sync now bundles extracted job requirements and interview round preps with your synced postings and applications, and Gliide reuses synced requirements and analyses across devices and models without re-running Extract or Suggest.
- Browser extension now clips external profiles (LinkedIn including sub-pages, GitHub, X, Bluesky, and portfolios) into Home chat as `@`-mentionable profiles with copy-ready profile suggestion cards, and moves its popup and options UI onto Svelte 5 with Paper & Ink tokens and editable raw-text previews.

## 0.16.3

- Review chat now reads the tailored resume (including swapped entries) when placing and measuring edits, verifies that proposals still fit on one page, and can auto-apply verified edits.
- Antigravity prompts and schemas now stream over stdin (`stream-json`) instead of CLI arguments — avoiding Windows' 8 KB / 32 KB command-line length limits on large postings — and Windows discovery prefers native `.exe` binaries over `.cmd` shims.

## 0.16.2

Changes since 0.16.0, including the Windows toolbar from the unpublished 0.16.1 tag.

- On a full one-page resume, Gliide can trim less relevant bullets from an experience bank entry and retry a swap when space opens up. For example, a four-bullet project can replace a three-bullet project without adding a page.
- Gliide gives more weight to bank entries that cover job requirements missing from your resume.
- In chat, ask Gliide to swap one entry for another or leave an entry out for this application. You can review each proposal before accepting it.
- On Windows, minimize, maximize, restore, and close now sit in the toolbar. Drag empty space in the toolbar or the top of the sidebar to move the window. Double-click empty toolbar space to maximize or restore.
