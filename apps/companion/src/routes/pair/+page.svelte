<script lang="ts">
  import { goto } from '$app/navigation';
  import { ensureCameraPermission, openCameraSettings, scanBarcode } from '$lib/api';
  import { session } from '$lib/stores/session.svelte';

  let host = $state('192.168.1.10');
  let port = $state(47831);
  let token = $state('');
  let error = $state('');
  let busy = $state(false);
  let cameraBlocked = $state(false);

  async function scanQr(): Promise<void> {
    error = '';
    cameraBlocked = false;
    const permission = await ensureCameraPermission();
    if (permission !== 'granted') {
      cameraBlocked = permission === 'denied';
      error = cameraBlocked
        ? 'Camera access is turned off. Enable it in system settings, or type the details below.'
        : 'Camera permission is needed to scan the code. Type the details below instead.';
      return;
    }
    const code = await scanBarcode('qr');
    if (!code) return;
    try {
      const uri = new URL(code);
      if (uri.protocol !== 'stridepos:' || uri.hostname !== 'pair') {
        throw new Error('That is not a Zedko pairing QR code');
      }
      host = uri.searchParams.get('host') ?? host;
      port = Number(uri.searchParams.get('port') ?? port);
      token = uri.searchParams.get('token') ?? '';
    } catch (cause) {
      error = cause instanceof Error ? cause.message : String(cause);
    }
  }

  async function connect(): Promise<void> {
    error = '';
    busy = true;
    try {
      await session.pair(host.trim(), Number(port), token.trim());
      await goto('/');
    } catch (cause) {
      error = cause instanceof Error ? cause.message : String(cause);
    } finally {
      busy = false;
    }
  }
</script>

<svelte:head>
  <title>Pair · Zedko Companion</title>
</svelte:head>

<div class="page">
  <header class="topbar">
    <button class="btn small" onclick={() => goto('/')}>← Back</button>
    <span class="page-title">Connect to till</span>
  </header>

  <section class="card">
    <p class="hint muted">
      Scan the pairing QR shown in the till's Settings → Phone &amp; tablet screen, or type the
      host, port and code by hand.
    </p>

    {#if session.platform === 'mobile'}
      <button class="btn wide qr-button" onclick={scanQr}>Scan pairing QR</button>
    {/if}

    <label class="stack">
      <span class="eyebrow">Host</span>
      <input class="field" bind:value={host} autocomplete="off" />
    </label>
    <label class="stack">
      <span class="eyebrow">Port</span>
      <input class="field" bind:value={port} type="number" />
    </label>
    <label class="stack">
      <span class="eyebrow">Pairing code</span>
      <input class="field" bind:value={token} placeholder="AB12 CD34 EF56" autocomplete="off" />
    </label>

    {#if error}
      <p class="error" role="alert">{error}</p>
      {#if cameraBlocked}
        <button class="btn wide" onclick={() => void openCameraSettings()}>Open camera settings</button>
      {/if}
    {/if}

    <button class="btn btn-primary wide" onclick={connect} disabled={busy || !token.trim()}>
      {busy ? 'Connecting…' : 'Test and connect'}
    </button>
  </section>
</div>

<style>
  .topbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .btn.small {
    min-height: var(--touch);
    padding: var(--space-xs) var(--space-md);
  }

  .hint {
    font-size: var(--type-small);
    margin-bottom: var(--space-lg);
  }

  .stack {
    display: flex;
    flex-direction: column;
    gap: var(--space-xs);
    margin-bottom: var(--space-md);
  }

  .wide {
    width: 100%;
    margin-top: var(--space-lg);
  }

  .qr-button {
    margin-bottom: var(--space-lg);
  }

  .error {
    padding: var(--space-sm);
    border: 1px solid var(--danger);
    border-radius: var(--radius-sm);
    color: var(--danger);
    font-size: var(--type-small);
  }
</style>
