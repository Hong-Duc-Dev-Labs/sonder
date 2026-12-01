<script lang="ts">
  import { onDestroy } from "svelte";
  import { app } from "../lib/app.svelte";
  import {
    commands,
    type MobilePairingQr,
    type MobileServerStatus,
  } from "../lib/bindings";
  import { t } from "../lib/i18n.svelte";
  import { reducedMotion } from "../lib/motion";
  import Icon from "./Icon.svelte";

  let status = $state<MobileServerStatus | null>(null);
  let busy = $state(false);
  let portDraft = $state("48210");
  let portDirty = $state(false);
  let qr = $state<MobilePairingQr | null>(null);
  let generatingQr = $state(false);
  let revokingId = $state<string | null>(null);
  let nowSec = $state(Math.floor(Date.now() / 1000));

  const timer = setInterval(() => {
    nowSec = Math.floor(Date.now() / 1000);
  }, 1000);

  onDestroy(() => {
    clearInterval(timer);
  });

  let remainingSec = $derived(qr ? Math.max(0, qr.expiresAt - nowSec) : 0);
  let qrExpired = $derived(qr != null && remainingSec <= 0);
  let countdownText = $derived.by(() => {
    const mins = Math.floor(remainingSec / 60);
    const secs = remainingSec % 60;
    return `${mins}:${secs.toString().padStart(2, "0")}`;
  });

  async function refreshStatus() {
    const st = await app.run(commands.mobileServerStatus());
    if (st) {
      status = st;
      if (!portDirty) portDraft = String(st.port);
    }
  }

  void refreshStatus();

  async function toggleEnabled(enabled: boolean) {
    if (busy) return;
    busy = true;
    const next = await app.setMobileServerEnabled(enabled);
    busy = false;
    if (next) {
      status = next;
      if (!portDirty) portDraft = String(next.port);
      if (!next.running) qr = null;
    }
  }

  async function savePort(e?: SubmitEvent) {
    e?.preventDefault();
    if (busy) return;
    const parsed = Number.parseInt(portDraft.trim(), 10);
    if (!Number.isFinite(parsed) || parsed < 1024 || parsed > 65535) {
      app.notify("warning", t("settings.mobile.invalidPort"));
      return;
    }
    busy = true;
    const next = await app.setMobileServerPort(parsed);
    busy = false;
    if (next) {
      status = next;
      portDraft = String(next.port);
      portDirty = false;
      qr = null;
      app.notify("info", t("settings.mobile.portSaved", { port: next.port }));
    }
  }

  async function generateQr() {
    if (generatingQr || !status?.running) return;
    generatingQr = true;
    const generated = await app.run(commands.mobileServerNewPairingQr());
    generatingQr = false;
    if (generated) {
      qr = generated;
      nowSec = Math.floor(Date.now() / 1000);
    }
  }

  async function revokeDevice(id: string, name: string) {
    if (revokingId) return;
    revokingId = id;
    const next = await app.run(commands.mobileServerRevokeDevice(id));
    revokingId = null;
    if (next) {
      status = next;
      app.notify("info", t("settings.mobile.deviceRevoked", { name }));
    }
  }

  function shortFingerprint(fp: string): string {
    return fp.slice(0, 16).toUpperCase();
  }

  function formatDate(unixSec: number): string {
    if (!unixSec) return "";
    return new Date(unixSec * 1000).toLocaleDateString();
  }
</script>

<section aria-labelledby="mobile-title" class:reduced={reducedMotion()}>
  <div class="group-head">
    <h3 id="mobile-title">{t("settings.mobile.title")}</h3>
  </div>

  <div class="card soft">
    <!-- Enable / Disable toggle -->
    <div class="row">
      <span class="icon"><Icon name="signal" size={18} /></span>
      <span class="info">
        <span class="name" id="mobile-enable-label">{t("settings.mobile.enable")}</span>
        <span class="dim small">{t("settings.mobile.enableHint")}</span>
      </span>
      <div class="segmented" role="radiogroup" aria-labelledby="mobile-enable-label">
        {#each [true, false] as on (on)}
          <button
            class="chip"
            role="radio"
            disabled={busy}
            aria-checked={(status?.enabled ?? app.settings.mobileServer?.enabled ?? false) === on}
            onclick={() => toggleEnabled(on)}
          >
            {on ? t("common.on") : t("common.off")}
          </button>
        {/each}
      </div>
    </div>

    <!-- Live Status & LAN Address -->
    <div class="row">
      <span class="status-wrap" aria-hidden="true">
        <span
          class="dot"
          class:ok={status?.running === true && !status?.error}
          class:warn={Boolean(status?.error)}
        ></span>
      </span>
      <span class="info">
        <span class="name">
          {#if status?.error}
            {t("settings.mobile.statusError")}
          {:else if status?.running}
            {t("settings.mobile.statusRunning")}
          {:else}
            {t("settings.mobile.statusStopped")}
          {/if}
        </span>
        {#if status?.error}
          <span class="warn-text small">{status.error}</span>
        {:else if status?.running && status.primaryUrl}
          <span class="dim small mono">{status.primaryUrl}</span>
          {#if status.addresses.length > 1}
            <span class="dim tiny mono">
              {status.addresses.slice(1).map((ip) => `https://${ip}:${status?.port}`).join(" · ")}
            </span>
          {/if}
        {:else if status?.running}
          <span class="dim small">{t("settings.mobile.noLanAddress")}</span>
        {:else}
          <span class="dim small">{t("settings.mobile.stoppedHint")}</span>
        {/if}
      </span>

      {#if status?.running}
        <button class="btn small" disabled={generatingQr} onclick={generateQr}>
          {qr ? t("settings.mobile.regenerateQr") : t("settings.mobile.pairButton")}
        </button>
      {/if}
    </div>

    <!-- Port Configuration -->
    <form class="row" onsubmit={savePort}>
      <span class="icon"><Icon name="globe" size={18} /></span>
      <span class="info">
        <label class="name" for="mobile-port-input">{t("settings.mobile.portLabel")}</label>
        <span class="dim small">{t("settings.mobile.portHint")}</span>
      </span>
      <div class="port-controls">
        <input
          id="mobile-port-input"
          class="port-input mono"
          type="number"
          min="1024"
          max="65535"
          value={portDraft}
          disabled={busy}
          oninput={(e) => {
            portDraft = (e.currentTarget as HTMLInputElement).value;
            portDirty = true;
          }}
        />
        <button class="btn small" type="submit" disabled={busy || !portDirty}>
          {t("settings.mobile.savePort")}
        </button>
      </div>
    </form>

    <!-- Pairing QR Panel -->
    {#if qr && status?.running}
      <div class="qr-panel">
        <div class="qr-box" class:expired={qrExpired}>
          <!-- Safe: SVG is generated locally by the Rust `qrcode` crate. -->
          <!-- eslint-disable-next-line svelte/no-at-html-tags -->
          {@html qr.svg}
        </div>
        <div class="qr-meta">
          <div class="name">{t("settings.mobile.qrTitle")}</div>
          <p class="dim small">{t("settings.mobile.qrHint")}</p>
          <div class="qr-details mono small">
            <div>
              <span class="dim">{t("settings.mobile.qrAddress")}:</span>
              <span>https://{qr.host}:{qr.port}</span>
            </div>
            <div>
              <span class="dim">{t("settings.mobile.qrFingerprint")}:</span>
              <span>{shortFingerprint(qr.fingerprint)}…</span>
            </div>
            <div>
              <span class="dim">{t("settings.mobile.qrExpires")}:</span>
              <span class:warn-text={qrExpired}>
                {qrExpired ? t("settings.mobile.qrExpired") : countdownText}
              </span>
            </div>
          </div>
          <div class="qr-actions">
            <button class="btn small" disabled={generatingQr} onclick={generateQr}>
              {t("settings.mobile.regenerateQr")}
            </button>
            <button class="btn ghost small" onclick={() => (qr = null)}>
              {t("settings.mobile.closeQr")}
            </button>
          </div>
        </div>
      </div>
    {/if}

    <!-- Paired Devices -->
    <div class="devices-block">
      <div class="devices-head">
        <span class="name">{t("settings.mobile.devicesTitle")}</span>
        <span class="dim small mono">{status?.devices.length ?? 0}</span>
      </div>
      {#if !status || status.devices.length === 0}
        <p class="dim small empty">{t("settings.mobile.devicesEmpty")}</p>
      {:else}
        <ul class="device-list">
          {#each status.devices as dev (dev.id)}
            <li class="device-row">
              <span class="info">
                <span class="name">{dev.name}</span>
                <span class="dim tiny">
                  {t("settings.mobile.pairedOn", { date: formatDate(dev.createdAt) })}
                </span>
              </span>
              <button
                class="btn ghost small danger"
                disabled={revokingId === dev.id}
                onclick={() => revokeDevice(dev.id, dev.name)}
              >
                {t("settings.mobile.revoke")}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </div>
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 4px;
  }

  h3 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    letter-spacing: 0.02em;
    color: var(--ink-2);
  }

  .card {
    border-radius: 14px;
    border: 1px solid var(--hairline);
    background: var(--soft);
    overflow: hidden;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 13px 16px;
    border-bottom: 1px solid var(--hairline);
    flex-wrap: wrap;
  }

  .row:last-child {
    border-bottom: none;
  }

  .icon,
  .status-wrap {
    width: 24px;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--ink-2);
    flex-shrink: 0;
  }

  .dot {
    width: 9px;
    height: 9px;
    border-radius: 999px;
    background: var(--ink-3);
    transition: background-color 180ms ease;
  }

  section.reduced .dot {
    transition: none;
  }

  .dot.ok {
    background: var(--ok);
    box-shadow: 0 0 8px rgb(111 207 151 / 0.55);
  }

  .dot.warn {
    background: var(--warn);
    box-shadow: 0 0 8px rgb(242 201 76 / 0.45);
  }

  .info {
    flex: 1 1 200px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .name {
    font-size: 14px;
    font-weight: 500;
    color: var(--ink);
  }

  .dim {
    color: var(--ink-2);
  }

  .small {
    font-size: 12.5px;
    line-height: 1.4;
  }

  .tiny {
    font-size: 11.5px;
    line-height: 1.35;
  }

  .mono {
    font-family: "Segoe UI Variable", system-ui, sans-serif;
    font-variant-numeric: tabular-nums;
    word-break: break-all;
  }

  .warn-text {
    color: var(--warn);
  }

  .segmented {
    display: inline-flex;
    padding: 3px;
    border-radius: 10px;
    background: rgb(255 255 255 / 0.04);
    border: 1px solid var(--hairline);
    gap: 2px;
  }

  .chip {
    border: 0;
    background: transparent;
    color: var(--ink-2);
    font-size: 12.5px;
    font-weight: 500;
    padding: 5px 12px;
    border-radius: 7px;
    cursor: pointer;
  }

  .chip[aria-checked="true"] {
    background: var(--soft-active);
    color: var(--ink);
  }

  .chip:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .port-controls {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .port-input {
    width: 96px;
    padding: 6px 10px;
    border-radius: 8px;
    border: 1px solid var(--hairline);
    background: rgb(0 0 0 / 0.35);
    color: var(--ink);
    font-size: 13px;
  }

  .btn {
    border: 1px solid var(--hairline);
    background: var(--soft-hover);
    color: var(--ink);
    border-radius: 9px;
    padding: 7px 13px;
    font-size: 12.5px;
    font-weight: 500;
    cursor: pointer;
  }

  .btn:hover:not(:disabled) {
    background: var(--soft-active);
  }

  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .btn.ghost {
    background: transparent;
  }

  .btn.danger {
    color: var(--error);
    border-color: rgb(255 138 128 / 0.25);
  }

  .qr-panel {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 18px;
    padding: 16px;
    border-bottom: 1px solid var(--hairline);
    background: rgb(0 0 0 / 0.24);
  }

  .qr-box {
    width: 188px;
    height: 188px;
    padding: 10px;
    border-radius: 12px;
    background: #ffffff;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .qr-box.expired {
    opacity: 0.35;
  }

  .qr-box :global(svg) {
    width: 100%;
    height: 100%;
    display: block;
  }

  .qr-meta {
    flex: 1 1 220px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .qr-meta p {
    margin: 0;
  }

  .qr-details {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 8px 10px;
    border-radius: 8px;
    background: rgb(255 255 255 / 0.04);
    border: 1px solid var(--hairline);
  }

  .qr-details > div {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }

  .qr-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    margin-top: 2px;
  }

  .devices-block {
    padding: 13px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .devices-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .empty {
    margin: 0;
  }

  .device-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .device-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 9px 12px;
    border-radius: 10px;
    background: rgb(255 255 255 / 0.03);
    border: 1px solid var(--hairline);
  }

  @media (prefers-reduced-motion: reduce) {
    .dot {
      transition: none;
    }
  }
</style>
