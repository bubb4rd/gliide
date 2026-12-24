<script lang="ts">
  import { onMount } from "svelte";
  import { browser } from "wxt/browser";
  import Keyboard from "@lucide/svelte/icons/keyboard";
  import Monitor from "@lucide/svelte/icons/monitor";
  import Button from "$lib/ui/Button.svelte";
  import Card from "$lib/ui/Card.svelte";
  import Icon from "$lib/ui/Icon.svelte";
  import Input from "$lib/ui/Input.svelte";
  import Kbd from "$lib/ui/Kbd.svelte";
  import { isValidPort, loadSettings, requestLoopbackPermission, saveSettings } from "../../lib/bridge";
  import { connectionLabels, connectionState } from "../../lib/preview";
  import { readHealth } from "../../lib/screen";
  import type { BridgeHealthState } from "../../lib/types";

  let token = $state("");
  let port = $state("");
  let portInput: Input;
  let portError = $state(false);
  let reveal = $state(false);
  let loaded = $state(false);
  let checking = $state(false);
  let saving = $state(false);
  let saved = $state(false);
  let error = $state("");
  let health = $state<BridgeHealthState | null>(null);
  let shortcut = $state<string | undefined>();
  let revision = 0;

  function edited() {
    revision++;
    saved = false;
    error = "";
    health = null;
    portError = false;
  }

  function validate() {
    const raw = port.trim();
    portError = !!raw && (!/^\d+$/.test(raw) || !isValidPort(Number(raw)));
    if (portError) portInput.focus();
    return !portError;
  }

  async function test() {
    if (!validate()) return;
    const current = revision;
    checking = true;
    error = "";
    health = null;
    try {
      const result = await readHealth({
        type: "TEST_CONNECTION", customPort: Number(port) || null, pairingToken: token.trim(),
      });
      if (current === revision) health = result;
    } catch {
      if (current === revision) error = "Couldn’t check the connection. Try again.";
    } finally {
      checking = false;
    }
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!loaded || saving || !validate()) return;
    saving = true;
    error = "";
    saved = false;
    try {
      const settings = await saveSettings({ pairingToken: token, customPort: Number(port) || null });
      token = settings.pairingToken;
      port = settings.customPort?.toString() ?? "";
      saved = true;
      reveal = false;
      if (!checking) void test();
    } catch {
      error = "Couldn’t save settings. Try again.";
    } finally {
      saving = false;
    }
  }

  async function allow() {
    if (await requestLoopbackPermission()) await test();
    else error = "Local access is still off.";
  }

  onMount(async () => {
    void browser.commands.getAll().then((commands) => {
      shortcut = commands.find((command) => command.name === "clip-to-gliide")?.shortcut ?? "";
    }).catch(() => {});
    const settings = await loadSettings();
    token = settings.pairingToken;
    port = settings.customPort?.toString() ?? "";
    loaded = true;
    await test();
  });
</script>

<main>
  <header>
    <div class="brand"><img src="/icon/48.png" alt="" />gliide</div>
    <h1 class="headline">Extension settings</h1>
  </header>
  <Card as="section" aria-labelledby="connection">
    <div class="row">
      <div>
        <h2 id="connection"><Icon icon={Monitor} weight="medium" />Desktop app</h2>
        <div class="status num" role="status">
          {#if checking || !loaded}
            Checking…
          {:else if health}
            <strong>{connectionLabels[connectionState(health)]}</strong>
            {#if health.status === "connected"}
              · gliide {health.version} · 127.0.0.1:{health.port}
            {:else if health.status === "permission-required"}
              <p>Local access to 127.0.0.1 is off.</p>
            {:else if health.reason === "protocol-mismatch"}
              <p>Update gliide and the extension.</p>
            {:else}
              <p>Enable browser clips in gliide → Settings → Sources.</p>
            {/if}
          {:else}
            Not tested
          {/if}
        </div>
      </div>
      {#if health?.status === "permission-required"}
        <Button onclick={allow}>Allow local connection</Button>
      {:else}
        <Button disabled={checking || !loaded} onclick={test}>Test connection</Button>
      {/if}
    </div>
    <form onsubmit={save} oninput={edited}>
      <div class="field">
        <label for="pairing-token">Pairing token</label>
        <div class="input-row">
          <Input
            id="pairing-token"
            type={reveal ? "text" : "password"}
            autocomplete="off"
            spellcheck="false"
            placeholder="From gliide → Settings → Sources"
            bind:value={token}
            disabled={!loaded || saving}
          />
          <Button size="lg" aria-controls="pairing-token" onclick={() => (reveal = !reveal)}>
            {reveal ? "Hide" : "Show"}
          </Button>
        </div>
      </div>
      <div class="field">
        <label for="custom-port">Custom port</label>
        <div class="port">
          <Input
            id="custom-port"
            class="num"
            inputmode="numeric"
            autocomplete="off"
            placeholder="Auto (47821–47825)"
            bind:this={portInput}
            bind:value={port}
            aria-invalid={portError}
            aria-describedby={portError ? "port-error" : undefined}
            disabled={!loaded || saving}
          />
        </div>
        {#if portError}
          <p id="port-error" class="error meta num" role="alert">Enter a port from 1024 to 65535.</p>
        {/if}
      </div>
      <div class="actions">
        {#if error}<p class="error" role="alert">{error}</p>{/if}
        <span role="status">{saved ? "Saved" : ""}</span>
        <Button type="submit" variant="primary" disabled={!loaded || saving}>
          {saving ? "Saving…" : "Save"}
        </Button>
      </div>
    </form>
  </Card>
  <section aria-labelledby="shortcut">
    <div class="shortcut">
      <h2 id="shortcut"><Icon icon={Keyboard} weight="medium" />Quick send</h2>
      {#if shortcut}
        <span class="keys">
          {#each shortcut.split("+") as key}<Kbd>{key}</Kbd>{/each}
        </span>
      {:else if shortcut === ""}
        <span class="meta">No shortcut set</span>
      {/if}
    </div>
    <p>Copies text when gliide is offline.</p>
    <p class="meta">
      {#if import.meta.env.FIREFOX}
        about:addons → Manage Extension Shortcuts
      {:else}
        chrome://extensions/shortcuts
      {/if}
    </p>
  </section>
</main>

<style>
  main {
    max-width: var(--column-max);
    margin-inline: auto;
    padding: var(--space-10) var(--space-4);
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-6);
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  header {
    display: grid;
    gap: var(--space-5);
    color: var(--ink);
  }
  .row, .shortcut, .input-row, .actions, h2, .keys {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .row, .shortcut {
    flex-wrap: wrap;
    justify-content: space-between;
    gap: var(--space-3);
  }
  .row > div {
    flex: 1 1 var(--sidebar-width);
  }
  .row, form {
    padding: var(--space-5);
  }
  .row {
    border-bottom: 1px solid var(--line);
  }
  h2 {
    color: var(--ink);
    font-size: var(--text-lg);
    line-height: var(--leading-lg);
    letter-spacing: var(--tracking-lg);
    font-weight: var(--weight-medium);
  }
  .status {
    margin-top: var(--space-2);
  }
  .status strong:first-child {
    color: var(--accent-text);
  }
  form, .field, main > section {
    display: grid;
    gap: var(--space-2);
  }
  form {
    gap: var(--space-5);
  }
  label {
    font-weight: var(--weight-medium);
    color: var(--ink);
  }
  .input-row :global(button) {
    width: var(--space-16);
  }
  .port {
    max-width: calc(3 * var(--space-16));
  }
  .actions {
    justify-content: end;
  }
  main > section {
    padding-inline: var(--space-5);
  }
  .keys {
    gap: var(--space-1);
  }
</style>
