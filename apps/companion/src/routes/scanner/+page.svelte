<script lang="ts">
  import { onMount } from 'svelte';
  import {
    ensureCameraPermission,
    openCameraSettings,
    scanBarcode,
    sendScan
  } from '$lib/api';
  import { session } from '$lib/stores/session.svelte';

  let barcode = $state('');
  let message = $state('');
  let cameraBlocked = $state(false);
  let sent = $state(0);

  async function send(code: string): Promise<void> {
    const value = code.trim();
    if (!value) return;
    try {
      await sendScan(value);
      sent += 1;
      message = `Sent ${value} to the till`;
      barcode = '';
    } catch (error) {
      message = error instanceof Error ? error.message : String(error);
    }
  }

  async function scanForTill(): Promise<void> {
    message = '';
    cameraBlocked = false;
    if (session.platform !== 'mobile') {
      await send(barcode || '9876543210001');
      return;
    }
    const permission = await ensureCameraPermission();
    if (permission !== 'granted') {
      cameraBlocked = permission === 'denied';
      message = cameraBlocked
        ? 'Camera access is turned off. Enable it in system settings, or type the barcode below.'
        : 'Camera permission is needed to scan. Type the barcode below instead.';
      return;
    }
    const code = await scanBarcode('product');
    if (code) await send(code);
    else message = 'No barcode read';
  }

  onMount(() => {
    type WakeLock = { release: () => Promise<void> };
    const nav = navigator as Navigator & {
      wakeLock?: { request: (type: string) => Promise<WakeLock> };
    };
    let lock: WakeLock | null = null;
    void nav.wakeLock?.request('screen').then((value) => { lock = value; }).catch(() => {});
    return () => {
      void lock?.release();
    };
  });
</script>

<svelte:head>
  <title>Scanner · Zedko Companion</title>
</svelte:head>

<div class="page">
  <header class="topbar">
    <span class="page-title">Scanner</span>
    <span class="muted small">Sent: {sent}</span>
  </header>

  {#if !session.status?.paired}
    <section class="card">
      <p>Connect to a till before scanning into it.</p>
      <a class="btn btn-primary wide" href="/pair">Connect to till</a>
    </section>
  {:else}
    <section class="card">
      <p class="muted">Scans here go straight to the till's cart. They do not change this device's sales.</p>
      <div class="frame" aria-label="Barcode camera preview">
        <span class="corner tl"></span>
        <span class="corner tr"></span>
        <span class="corner bl"></span>
        <span class="corner br"></span>
      </div>
      <button class="btn btn-primary wide" onclick={() => void scanForTill()}>
        {session.platform === 'mobile' ? 'Scan for till' : 'Simulate a scan to the till'}
      </button>

      <label class="stack">
        <span class="eyebrow">Or type a barcode</span>
        <input class="field" bind:value={barcode} inputmode="numeric" aria-label="Barcode" />
      </label>
      <button class="btn wide" disabled={!barcode.trim()} onclick={() => void send(barcode)}>
        Send to till
      </button>

      {#if message}
        <p class="status" role="status">{message}</p>
      {/if}
      {#if cameraBlocked}
        <button class="btn wide" onclick={() => void openCameraSettings()}>Open camera settings</button>
      {/if}
    </section>
  {/if}
</div>

<style>
  .page { padding: var(--space-lg); padding-bottom: calc(var(--nav-row) + var(--space-xl)); }
  .topbar { display: flex; align-items: center; justify-content: space-between; margin-bottom: var(--space-lg); }
  .page-title { font-size: var(--type-heading); font-weight: 600; }
  .small { font-size: var(--type-small); }
  .card > p { margin-bottom: var(--space-lg); }
  .stack { display: flex; flex-direction: column; gap: var(--space-xs); margin-top: var(--space-lg); }
  .eyebrow { font-size: var(--type-small); color: var(--text-muted); text-transform: uppercase; }
  .wide { width: 100%; margin-top: var(--space-lg); }
  .status { margin-top: var(--space-lg); font-size: var(--type-small); }
  .frame {
    position: relative;
    width: 100%;
    aspect-ratio: 3 / 2;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--surface-alt);
  }
  .corner { position: absolute; width: 28px; height: 28px; border-color: var(--accent); border-style: solid; }
  .tl { top: 12px; left: 12px; border-width: 2px 0 0 2px; }
  .tr { top: 12px; right: 12px; border-width: 2px 2px 0 0; }
  .bl { bottom: 12px; left: 12px; border-width: 0 0 2px 2px; }
  .br { bottom: 12px; right: 12px; border-width: 0 2px 2px 0; }
</style>
