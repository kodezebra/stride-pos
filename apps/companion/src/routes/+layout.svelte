<script lang="ts">
  import '../app.css';
  import { onMount } from 'svelte';
  import type { Snippet } from 'svelte';
  import BottomNav from '$lib/components/BottomNav.svelte';
  import StatusStrip from '$lib/components/StatusStrip.svelte';
  import { session } from '$lib/stores/session.svelte';

  let { children }: { children: Snippet } = $props();

  onMount(() => {
    void session.load();
  });

  // The paired till owns the shop's accent. Fall back to the CSS defaults --
  // never to a literal here -- so an unpaired phone still wears the Zedko
  // default and a missing value cannot break the palette.
  $effect(() => {
    const status = session.status;
    if (!status) return;
    const root = document.documentElement;
    const fallback = getComputedStyle(root);
    const apply = (name: string, value: string | null | undefined, defaultVar: string) => {
      root.style.setProperty(name, value || fallback.getPropertyValue(defaultVar).trim());
    };
    apply('--accent', status.accent, '--accent-default');
    apply('--accent-text', status.accent_text, '--accent-text-default');
    apply('--accent-soft', status.accent_soft, '--accent-soft-default');
  });
</script>

<StatusStrip />

<main>
  {@render children()}
</main>

<BottomNav />

<style>
  main {
    min-height: calc(100vh - var(--status-height));
  }

  @media (min-width: 1024px) {
    main {
      max-width: 1180px;
      margin: 0 auto;
    }
  }
</style>
