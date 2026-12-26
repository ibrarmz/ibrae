<script>
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { media, focus, claude, clock, claudeElapsed, focusRemaining, focusMins, fmt, settings, weather } from './store.svelte.js';
  import { dayTag, deg, hourTag, uses12h, wxDetail, wxInfo } from './weather.js';
  import { icon } from './icons.js';
  import Cover from './Cover.svelte';

  let { go } = $props();
  let memory = $state(null);

  // Only measured while this panel is on screen.
  onMount(() => {
    const read = () => invoke('island_memory').then((mb) => (memory = mb));
    read();
    const id = setInterval(read, 5000);
    return () => clearInterval(id);
  });

  const now = $derived(new Date(clock.now));
  const musicLine = $derived(
    media.track.active
      ? `${media.track.title || 'Sin título'}${media.track.artist ? ' · ' + media.track.artist : ''}`
      : 'Nada sonando',
  );
  const claudeLine = $derived.by(() => {
    const s = claude.session;
    if (!s) return claude.hooks === false ? 'Sin conectar' : 'Sin sesión activa';
    if (s.status === 'waiting') return 'Pide permiso';
    const what = s.detail ? ` · ${s.detail}` : '';
    if (s.status === 'error') return s.label === 'LÍMITE' ? 'Llegó al límite de uso' : 'Se detuvo por un error';
    if (s.status === 'done') return `Terminó en ${fmt.short(claudeElapsed())}`;
    return `${s.label.charAt(0)}${s.label.slice(1).toLowerCase()}${what}`;
  });
  // Shown once a forecast has arrived (switched on and a city picked in Ajustes).
  const wx = $derived(settings.weather && weather.data?.temp != null ? weather.data : null);
  const wxLook = $derived(wx && wxInfo(wx.code, wx.is_day));

  // The third card: the weather, unless it's off (no city) or a focus session
  // is running, when its countdown matters more.
  const showWx = $derived(wx && !focus.running);
  // Clicking the weather card swaps the cards for the forecast.
  let forecast = $state(false);
  const h12 = $derived(uses12h(settings.clock));
  const wet = (p) => p != null && p >= 40;

  const focusLine = $derived(
    focus.running ? `${fmt.mmss(focusRemaining())} restantes` : `${focusMins()}:00 · listo para iniciar`,
  );
</script>

<div class="home">
  <div class="clock">
    <div class="big">{fmt.hm(now).replace(/\s?[ap]\.?\s?m\.?$/i, '')}</div>
    <div class="date">{fmt.dateLong(now)}</div>
    {#if settings.tabs.includes('focus') || focus.sessions > 0}
      <div class="date">{focus.sessions} {focus.sessions === 1 ? 'sesión' : 'sesiones'} de focus hoy</div>
    {/if}
    {#if memory !== null}<div class="mem">Esta isla usa {memory} MB</div>{/if}
  </div>
  {#if forecast && wx}
  <div class="fc">
    <div class="fchead">
      <span class="label">PRONÓSTICO{wx.place ? ` · ${wx.place.toUpperCase()}` : ''}</span>
      <button class="x" aria-label="Cerrar el pronóstico" onclick={() => (forecast = false)}>{@html icon('x', 14, 2)}</button>
    </div>
    <div class="hours">
      {#each wx.hours ?? [] as h (h.at)}
        {@const look = wxInfo(h.code, h.is_day)}
        <div class="slot" title={look.label}>
          <span class="when">{hourTag(h.at, h12)}</span>
          <span class="sico">{@html icon(look.icon, 18, 1.8)}</span>
          <span class="num t">{deg(h.temp)}</span>
          <span class="p" class:wet={wet(h.prob)}>{h.prob ?? 0}%</span>
        </div>
      {/each}
    </div>
    <div class="days">
      {#each wx.days ?? [] as d (d.at)}
        {@const look = wxInfo(d.code, true)}
        <div class="day" title={look.label}>
          <span class="dico">{@html icon(look.icon, 16, 1.8)}</span>
          <span class="dtxt">
            <span class="when">{dayTag(d.at, clock.now)}</span>
            <span class="num">{deg(d.max)} <span class="lo">{deg(d.min)}</span></span>
          </span>
          {#if wet(d.prob)}<span class="p wet">{d.prob}%</span>{/if}
        </div>
      {/each}
    </div>
  </div>
  {:else}
  <div class="cards">
    <button class="card" onclick={() => go('music')}>
      <Cover size={34} radius={9} />
      <span class="txt"><span class="label">MÚSICA</span><span class="v">{musicLine}</span></span>
    </button>
    <button class="card" onclick={() => go('claude')}>
      <span class="ico clay" class:wait={claude.session?.status === 'waiting'}>{@html icon('spark', 16, 2)}</span>
      <span class="txt"><span class="label">CLAUDE</span><span class="v">{claudeLine}</span></span>
    </button>
    {#if showWx}
      <button class="card" title={wx.error ? `Sin actualizar: ${wx.error}` : 'Ver el pronóstico'} onclick={() => (forecast = true)}>
        <span class="ico wx">{@html icon(wxLook.icon, 18, 1.8)}</span>
        <span class="txt">
          <span class="label">CLIMA{wx.place ? ` · ${wx.place.toUpperCase()}` : ''}</span>
          <span class="v"><span class="num">{deg(wx.temp)}</span> {wxLook.label}</span>
          <span class="sub">{wxDetail(wx)}</span>
        </span>
      </button>
    {:else if focus.running || settings.tabs.includes('focus')}
      <button class="card" onclick={() => go('focus')}>
        <span class="ico">{@html icon('timer', 16, 2)}</span>
        <span class="txt"><span class="label">FOCUS</span><span class="v">{focusLine}</span></span>
      </button>
    {/if}
  </div>
  {/if}
</div>

<style>
  .home {
    position: absolute;
    inset: 8px 0 6px;
    display: grid;
    grid-template-columns: minmax(0, 1fr) 300px;
    gap: 24px;
  }
  .clock { display: flex; flex-direction: column; justify-content: center; gap: 8px; }
  .big { font-size: 64px; line-height: 1; font-weight: 500; letter-spacing: -0.02em; }
  .date { font-family: var(--sans); font-size: 14px; color: var(--dim); }
  .date:first-letter { text-transform: uppercase; }
  .mem { font-size: 11px; color: var(--faint); margin-top: 4px; }
  .cards { display: flex; flex-direction: column; justify-content: center; gap: 8px; }
  .card {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    text-align: left;
    padding: 10px 12px;
    border-radius: 14px;
    background: rgba(255, 255, 255, 0.06);
    transition: background 0.2s;
  }
  .card:hover { background: rgba(255, 255, 255, 0.11); }
  .ico {
    width: 34px;
    height: 34px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 9px;
    background: rgba(139, 92, 246, 0.22);
    color: var(--violet);
  }
  .ico.wx { background: rgba(245, 194, 107, 0.18); color: #f5c26b; }
  .fc { display: flex; flex-direction: column; justify-content: center; gap: 10px; min-width: 0; }
  .fchead { display: flex; align-items: center; justify-content: space-between; }
  .x { display: grid; place-items: center; width: 24px; height: 24px; border-radius: 7px; color: var(--dim); }
  .x:hover { background: rgba(255, 255, 255, 0.1); color: var(--fg); }
  .hours { display: grid; grid-template-columns: repeat(6, 1fr); gap: 4px; padding: 8px 4px; border-radius: 14px; background: rgba(255, 255, 255, 0.06); }
  .slot { display: flex; flex-direction: column; align-items: center; gap: 4px; min-width: 0; }
  .when { font-family: var(--sans); font-size: 10.5px; color: var(--dim); white-space: nowrap; }
  .sico, .dico { display: grid; color: #f5c26b; }
  .t { font-size: 13px; }
  .p { font-family: var(--sans); font-size: 10px; color: var(--faint); }
  .p.wet { color: #7dd3fc; }
  .days { display: grid; grid-template-columns: repeat(3, 1fr); gap: 6px; }
  .day { display: flex; align-items: center; gap: 7px; min-width: 0; padding: 7px 8px; border-radius: 12px; background: rgba(255, 255, 255, 0.06); }
  .dtxt { display: flex; flex-direction: column; gap: 1px; min-width: 0; }
  .dtxt .num { font-size: 12px; white-space: nowrap; }
  .lo { color: var(--faint); }
  .day .p { margin-left: auto; }
  .sub { font-family: var(--sans); font-size: 11px; color: var(--faint); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .ico.clay { background: rgba(217, 119, 87, 0.22); color: #e8916f; }
  .ico.wait { background: rgba(255, 140, 60, 0.3); color: #ffb585; }
  .txt { min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .v { font-family: var(--sans); font-size: 13px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
</style>
