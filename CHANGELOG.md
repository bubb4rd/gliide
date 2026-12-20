# Changelog

## 0.16.3

- Review chat now reads the tailored resume (including swapped entries) when placing and measuring edits, verifies that proposals still fit on one page, and can auto-apply verified edits.
- Antigravity prompts and schemas now stream over stdin (`stream-json`) instead of CLI arguments — avoiding Windows' 8 KB / 32 KB command-line length limits on large postings — and Windows discovery prefers native `.exe` binaries over `.cmd` shims.

## 0.16.2

Changes since 0.16.0, including the Windows toolbar from the unpublished 0.16.1 tag.

- On a full one-page resume, Gliide can trim less relevant bullets from an experience bank entry and retry a swap when space opens up. For example, a four-bullet project can replace a three-bullet project without adding a page.
- Gliide gives more weight to bank entries that cover job requirements missing from your resume.
- In chat, ask Gliide to swap one entry for another or leave an entry out for this application. You can review each proposal before accepting it.
- On Windows, minimize, maximize, restore, and close now sit in the toolbar. Drag empty space in the toolbar or the top of the sidebar to move the window. Double-click empty toolbar space to maximize or restore.
