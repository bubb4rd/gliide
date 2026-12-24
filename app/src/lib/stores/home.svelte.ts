// Home workspace agent state shared between the sidebar (Chats list, New chat, Quick search) and `/` (Home chat
// canvas, active thread, and live Desk preview).

import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { revealLabel } from "$lib/platform";
import {
  appError,
  cancel,
  exportMasterPdf,
  homeAccept,
  homeDeleteProfile,
  homeDeleteThread,
  homePinThread,
  homeProfiles,
  homeReject,
  homeRenameThread,
  homeSend,
  homeThread,
  homeThreads,
  homeTweak,
  homeUndo,
  type ClippedProfileDto,
  type HomeActionPatch,
  type HomeMention,
  type HomeThreadRow,
  type HomeThreadView,
  type ProfileClipEvent,
} from "$lib/api";
import { toast } from "$lib/ui/toast.svelte";
import { app } from "./app.svelte";

class HomeStore {
  /** Saved Home chat threads, pinned first then newest updated first. */
  threads = $state<HomeThreadRow[]>([]);
  threadsLoaded = $state(false);
  /** Remembered clipped profiles (LinkedIn, GitHub, portfolios, etc.) newest updated first. */
  profiles = $state<ClippedProfileDto[]>([]);
  /** Currently open thread on `/`, or `null` for a fresh landing canvas. */
  active = $state<HomeThreadView | null>(null);
  /** Optimistic user message shown while `homeSend` is in flight. */
  draftAsk = $state<{ text: string; mentions: HomeMention[]; startedAt: number } | null>(null);
  sending = $state(false);
  acting = $state(false);
  exporting = $state(false);
  /** Unified Quick Search (`⌘K`) sheet in the shell. */
  searchOpen = $state(false);
  /** Whether the split Desk preview pane is shown when the active thread touches a master. */
  previewOpen = $state(true);
  /** Pending prefill text pushed from outside the composer (e.g., a dropped `.ics` invite or clipped profile). */
  pendingDraft = $state<string | null>(null);
  /** Pending mention chips pushed from outside the composer (e.g., a clipped profile from the browser extension). */
  pendingMentions = $state<HomeMention[]>([]);

  /** Pushes `text` into the currently mounted Home composer. */
  queueDraft(text: string) {
    this.pendingDraft = text;
  }

  /** Consumes any queued prefill text. */
  takeDraft(): string | null {
    const next = this.pendingDraft;
    this.pendingDraft = null;
    return next;
  }

  /** Pushes a mention chip into the currently mounted Home composer. */
  queueMention(mention: HomeMention) {
    if (!this.pendingMentions.some((m) => m.kind === mention.kind && m.id === mention.id)) {
      this.pendingMentions = [...this.pendingMentions, mention];
    }
  }

  /** Consumes any queued mention chips. */
  takeMentions(): HomeMention[] {
    const next = this.pendingMentions;
    this.pendingMentions = [];
    return next;
  }

  async refreshThreads() {
    try {
      this.threads = await homeThreads();
      this.threadsLoaded = true;
    } catch (e) {
      console.error(`homeThreads: ${appError(e).message}`);
    }
  }

  async refreshProfiles() {
    try {
      this.profiles = await homeProfiles();
    } catch (e) {
      console.error(`homeProfiles: ${appError(e).message}`);
    }
  }

  async deleteProfile(id: string) {
    try {
      this.profiles = await homeDeleteProfile(id);
      toast("Removed saved profile");
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    }
  }

  /** Accepts a profile clipped from the browser extension: updates remembered list, attaches mention chip, toasts. */
  acceptProfileClip(ev: ProfileClipEvent) {
    this.profiles = [ev.profile, ...this.profiles.filter((p) => p.id !== ev.profile.id)];
    this.queueMention({ kind: "profile", id: ev.profile.id, label: ev.profile.label });
    const section = formatSectionKey(ev.sectionKey);
    if (!this.active && !this.pendingDraft) {
      this.queueDraft(
        `Review my ${ev.profile.label} against my experience bank, master resumes, and saved jobs, and suggest high-impact edits.`,
      );
    }
    const detail = section
      ? `Attached ${ev.profile.label} (${section}) to chat`
      : ev.updated
        ? `Updated ${ev.profile.label} in chat`
        : `Attached ${ev.profile.label} to chat`;
    toast(detail, { tone: "gain" });
  }

  /** Opens thread `id` (or refreshes it if already open). */
  async open(id: string): Promise<boolean> {
    try {
      const view = await homeThread(id);
      this.active = view;
      if (view.preview) this.previewOpen = true;
      return true;
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
      return false;
    }
  }

  /** Resets to a fresh empty chat canvas (New chat `⌘N`). */
  reset() {
    this.active = null;
    this.draftAsk = null;
  }

  /** Sends `message` on the active thread (or starts a new thread when `active` is null). */
  async send(message: string, mentions: HomeMention[] = []): Promise<HomeThreadView | null> {
    const trimmed = message.trim();
    if (!trimmed || this.sending) return null;
    this.sending = true;
    this.draftAsk = { text: trimmed, mentions, startedAt: performance.now() };
    try {
      const view = await homeSend(this.active?.thread.id ?? null, trimmed, mentions);
      this.active = view;
      if (view.preview) this.previewOpen = true;
      void this.refreshThreads();
      void app.refreshModels();
      return view;
    } catch (e) {
      const err = appError(e);
      if (err.kind !== "cancelled") {
        toast(err.message, { tone: "danger" });
      }
      return null;
    } finally {
      this.sending = false;
      this.draftAsk = null;
    }
  }

  /** Stops the in-flight Home model call if any. */
  stop() {
    const id = this.active?.thread.id;
    if (id) void cancel(`home:${id}`);
    // Also cancel any call whose job starts with `home:` (e.g. brand-new thread before its id came back).
    for (const c of app.calls) {
      if (c.job.startsWith("home:")) void cancel(c.job);
    }
  }

  async accept(turnId: string, cardIds: string[] = []) {
    if (this.acting) return;
    this.acting = true;
    try {
      const view = await homeAccept(turnId, cardIds);
      this.active = view;
      if (view.preview) this.previewOpen = true;
      void this.#refreshWorkspace();
      const count = cardIds.length || 1;
      toast(count === 1 ? "Change applied" : "Changes applied", { tone: "gain" });
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    } finally {
      this.acting = false;
    }
  }

  async reject(turnId: string, cardIds: string[] = []) {
    if (this.acting) return;
    this.acting = true;
    try {
      this.active = await homeReject(turnId, cardIds);
      void this.refreshThreads();
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    } finally {
      this.acting = false;
    }
  }

  async tweak(turnId: string, cardId: string, patch: HomeActionPatch) {
    if (this.acting) return;
    this.acting = true;
    try {
      this.active = await homeTweak(turnId, cardId, patch);
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    } finally {
      this.acting = false;
    }
  }

  async undo(turnId: string, cardIds: string[] = []) {
    if (this.acting) return;
    this.acting = true;
    try {
      this.active = await homeUndo(turnId, cardIds);
      void this.#refreshWorkspace();
      toast("Change undone");
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    } finally {
      this.acting = false;
    }
  }

  async rename(threadId: string, title: string) {
    try {
      const updated = await homeRenameThread(threadId, title);
      this.threads = this.threads.map((t) => (t.id === threadId ? updated : t));
      if (this.active?.thread.id === threadId) {
        this.active = { ...this.active, thread: updated };
      }
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    }
  }

  async pin(threadId: string, pinned: boolean) {
    try {
      await homePinThread(threadId, pinned);
      await this.refreshThreads();
      if (this.active?.thread.id === threadId) {
        const match = this.threads.find((t) => t.id === threadId);
        if (match) this.active = { ...this.active, thread: match };
      }
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    }
  }

  async remove(threadId: string) {
    try {
      this.threads = await homeDeleteThread(threadId);
      if (this.active?.thread.id === threadId) {
        this.active = null;
      }
      toast("Chat deleted");
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    }
  }

  async exportPreviewPdf() {
    const masterId = this.active?.preview?.masterId;
    if (!masterId || this.exporting) return;
    this.exporting = true;
    try {
      const exported = await exportMasterPdf(masterId);
      toast(`Exported ${exported.fileName}`, {
        tone: "gain",
        action: {
          label: revealLabel,
          run: () => void revealItemInDir(exported.path),
        },
      });
    } catch (e) {
      toast(appError(e).message, { tone: "danger" });
    } finally {
      this.exporting = false;
    }
  }

  async #refreshWorkspace() {
    await Promise.all([
      this.refreshThreads(),
      app.refreshLibrary(),
      app.refreshJobs(),
      app.refreshApplications(),
    ]);
  }
}

export const home = new HomeStore();

function formatSectionKey(key: string): string {
  const clean = key.trim().toLowerCase();
  if (!clean || clean === "main") return "";
  const part = clean.startsWith("details/") ? clean.slice("details/".length) : clean;
  return part
    .split(/[-_]+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(" ");
}
