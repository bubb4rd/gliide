# gliide · Gull logo refresh

**Status — direction selected, production artwork pending.** The gull leads. Keep the paper glider in reserve.
The current bird stays in use until the new icon passes the size tests below.

**Scope.** Change the mark and its exports. Keep the lowercase gliide name, [Paper & Ink](DESIGN.md),
[cobalt #1344C5](tokens.css), typography, layout and product behavior. Leave the meadow, company logos,
job sources and AI provider icons alone.

## 1. Prove the gull at real sizes

- [x] Save the four gull studies and two glider alternatives in `gliide-pixel-comparisons.figcraft`
  on the shortlist page. The source squares are 640 × 640 with a 4 px dither grid.
- [x] Preview the cobalt and reversed studies at 16, 24, 48 and 128 px. At 16 px the white breast
  nearly disappears on paper. White on cobalt holds together better.
- [ ] Compare the current icon, the reversed gull and a simplified small gull at 16, 24, 32, 44,
  48, 64, 128 and 256 px. View at actual size on light and dark surfaces, at 1× and 2×.
  Preserve the raised wing, short tail and gap between the head and wing. Remove isolated pixels
  and widen narrow gaps wherever the silhouette breaks. Record where to switch artwork.
- [ ] Choose the primary mark, app tile and small icon together. Start with the textured cobalt
  gull on paper for large uses, white on cobalt for the tile and one ink for small uses.
  Check spacing beside the existing gliide name. Keep navy as a study unless selected.

## 2. Prepare the masters

- [ ] Freeze a versioned copy in FigCraft. Document minimum size, clear space, approved backgrounds
  and examples of the mark alone and with the name. Export clean SVGs and size-specific PNGs.
  Keep the transparent mark separate from the square tile. Check the SVGs for baked-in backgrounds.
- [ ] Keep the old asset set in Git for rollback. Prepare both 1024 × 1024 sources in
  `app/src-tauri/` — `app-icon.png` with desktop padding and transparency, and `icon-art.png`
  with full-bleed artwork for future iOS use.

## 3. Update each surface

| Surface | Change and verify |
|---|---|
| Desktop | From `app/`, run `pnpm tauri icon src-tauri/app-icon.png`. Review the generated `src-tauri/icons/` against [the bundle configuration](../app/src-tauri/tauri.conf.json). Check the macOS Dock, Windows taskbar, installer and notifications. Inspect the small sizes inside the ICO and ICNS files. |
| In-app | Refresh `app/static/icon.png`, currently a copy of `icons/128x128@2x.png`. Check [Startup](../app/src/routes/Startup.svelte) at 48 px and [What’s new](../app/src/lib/ui/WhatsNew.svelte) without a release picture at 44 px. Review the separate 64 px `app/static/favicon.png`. |
| Browser extension | Export 16, 32, 48 and 128 px PNGs to `extension/public/icon/`. Check both icon lists in [WXT](../extension/wxt.config.ts), the toolbar, and the popup and options headers. The headers show the 48 px file at 24 px. |
| Public materials | Check the [README](../README.md) image, which already uses the generated 256 px icon. Inventory current screenshots, extension listings, site and social assets. Replace only those that show the old mark. |

## 4. Verify and release

- [ ] Run `node design/lint.mjs` at the repo root, then `pnpm check` and `pnpm build` in `app/`.
  In `extension/`, run `pnpm typecheck`, `pnpm test`, `pnpm build` and `pnpm build:firefox`.
- [ ] Inspect installed builds on a fresh install and an upgrade. Check for stale icons, double
  padding, clipped wingtips and lost contrast. Save before-and-after proofs with the approved masters.
- [ ] Coordinate the [desktop release](../RELEASING.md), [extension packages](../extension/README.md)
  and public assets. Keep app identifiers and update channels unchanged. If a size fails, restore
  the previous assets for that package and rebuild it through the usual release process.
