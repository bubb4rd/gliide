import { resolve } from "node:path";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "wxt";

export default defineConfig({
  manifestVersion: 3,
  alias: { "$lib/ui": "../app/src/lib/ui" },
  vite: () => ({
    plugins: [svelte()],
    resolve: { dedupe: ["svelte", "@lucide/svelte"] },
  }),
  hooks: {
    "build:publicAssets"(_, files) {
      for (const name of ["Inter-OFL.txt", "SourceSerif4-OFL.md"]) {
        files.push({ absoluteSrc: resolve("../design/fonts", name), relativeDest: name });
      }
    },
  },
  // Keep the Firefox review archive reproducible without including the rest of the desktop app.
  zip: {
    sourcesRoot: resolve(".."),
    excludeSources: ["**/*"],
    includeSources: [
      "extension/{entrypoints,lib,public,tests}/**/*",
      "extension/{*.ts,package.json,pnpm-lock.yaml,tsconfig.json,README.md}",
      "design/{tokens.css,fonts/*}",
      "app/src/app.css",
      "app/src/lib/ui/{Button,Card,Icon,Input,Kbd,Segmented,Textarea}.svelte",
    ],
  },
  manifest: ({ browser }) => ({
    name: "gliide",
    description:
      "Copy clean text or send job postings and profiles directly to gliide.",
    permissions: ["activeTab", "scripting", "clipboardWrite", "storage"],
    host_permissions: ["http://127.0.0.1/*"],
    icons: {
      16: "icon/16.png",
      32: "icon/32.png",
      48: "icon/48.png",
      128: "icon/128.png",
    },
    action: {
      default_title: "Clip to gliide",
      default_icon: {
        16: "icon/16.png",
        32: "icon/32.png",
        48: "icon/48.png",
        128: "icon/128.png",
      },
    },
    commands: {
      "clip-to-gliide": {
        suggested_key: {
          default: "Alt+Shift+G",
          mac: "Alt+Shift+G",
        },
        description: "Send current job posting or profile to gliide",
      },
    },
    ...(browser === "firefox"
      ? {
          browser_specific_settings: {
            gecko: {
              id: "clipper@gliide.app",
              strict_min_version: "121.0",
              data_collection_permissions: {
                required: ["none"],
              },
            },
          },
        }
      : {}),
  }),
});
