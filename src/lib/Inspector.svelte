<script lang="ts">
  // Right column, read like a log rather than a stack of cards: the agent's plan (Progreso, a real
  // sequence, so it's numbered), what it did (Actividad: time · verb · target, repeats folded) and the
  // diff summary (Cambios: status letter, file, +/− in columns, like `git status --stat`).
  import { api, type Insight, type Changes } from "./api";
  import { Check } from "@lucide/svelte";
  import FileTree from "./FileTree.svelte";

  let { path, changes, active, onOpenFile, onOpenChange }: {
    path: string | null; changes: Changes | null; active: boolean;
    onOpenFile: (file: string) => void; onOpenChange: (file: string) => void;
  } = $props();
  let tab = $state<"agente" | "archivos" | "cambios">("agente");
  const changedSet = $derived(new Set((changes?.files ?? []).map((f) => f.path)));
  let insight = $state<Insight | null>(null);

  $effect(() => {
    const p = path;
    insight = null;
    if (!p) return;
    const load = () => api.insight(p).then((v) => (insight = v)).catch(() => {});
    load();
    const iv = setInterval(load, active ? 3000 : 12000); // faster while the agent works
    return () => clearInterval(iv);
  });

  const done = $derived(insight?.todos.filter((t) => t.status === "completed").length ?? 0);
  const total = $derived(insight?.todos.length ?? 0);

  // "Ejecutó npm run build" → verb + target; consecutive identical entries fold into one with ×N
  const VERBS: Record<string, string> = { run: "run", edit: "edit", read: "read", search: "search", web: "web", agent: "agent" };
  const log = $derived.by(() => {
    const out: { kind: string; verb: string; target: string; ts: string; n: number }[] = [];
    for (const a of insight?.activity ?? []) {
      const sp = a.text.indexOf(" ");
      const verb = sp > 0 ? a.text.slice(0, sp) : a.text;
      const target = sp > 0 ? a.text.slice(sp + 1) : "";
      const last = out[out.length - 1];
      if (last && last.verb === verb && last.target === target) { last.n++; continue; }
      out.push({ kind: VERBS[a.kind] ?? "other", verb, target, ts: a.ts, n: 1 });
    }
    return out.slice(0, 12);
  });
  function ago(ts: string) {
    const t = Date.parse(ts);
    if (!t) return "";
    const s = Math.round((Date.now() - t) / 1000);
    return s < 60 ? "ahora" : s < 3600 ? `${Math.round(s / 60)}m` : s < 86400 ? `${Math.round(s / 3600)}h` : `${Math.round(s / 86400)}d`;
  }
  const n = (v: number) => v.toLocaleString("es-MX");
  const dir = (p: string) => (p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "");
  const base = (p: string) => p.split("/").pop() ?? p;
</script>

<aside class="insp card">
  <nav class="tabs">
    <button class:on={tab === "agente"} onclick={() => (tab = "agente")}>Agente</button>
    <button class:on={tab === "archivos"} onclick={() => (tab = "archivos")}>Archivos</button>
    <button class:on={tab === "cambios"} onclick={() => (tab = "cambios")}>Cambios{#if changes?.files.length}<i>{changes.files.length}</i>{/if}</button>
  </nav>

  {#if tab === "archivos"}
    <div class="pane">
      {#if path}<FileTree {path} changed={changedSet} onOpen={onOpenFile} />{:else}<p class="empty">Selecciona una tarea</p>{/if}
    </div>
  {:else if tab === "cambios"}
    <div class="pane">
      {@render diffHead()}
      {#each changes?.files ?? [] as f (f.path)}{@render fileRow(f, true)}{/each}
      {#if !changes?.files.length}<p class="empty">Sin cambios todavía</p>{/if}
    </div>
  {:else}
    <div class="pane">
      <section>
        <header><span class="cap">Progreso</span>{#if total}<span class="num">{done}<em>/{total}</em></span>{/if}</header>
        {#if total}
          <ol class="plan">
            {#each insight!.todos as t, i}
              <li class:ok={t.status === "completed"} class:now={t.status === "in_progress"}>
                <span class="step">{#if t.status === "completed"}<Check size={11} strokeWidth={3} />{:else}{i + 1}{/if}</span>
                <span class="what">{t.content}</span>
              </li>
            {/each}
          </ol>
        {:else}
          <p class="empty">{path ? "Cuando el agente arme su lista de pasos, aparece aquí." : "Selecciona una tarea"}</p>
        {/if}
      </section>

      <section>
        <header><span class="cap">Actividad</span>{#if active}<span class="live">en vivo</span>{/if}</header>
        {#if log.length}
          <ul class="log">
            {#each log as e, i (i)}
              <li data-k={e.kind} title={`${e.verb} ${e.target}`}>
                <time>{ago(e.ts)}</time>
                <b>{e.verb}</b>
                <span class="tgt">{e.target}</span>
                {#if e.n > 1}<span class="rep">×{e.n}</span>{/if}
              </li>
            {/each}
          </ul>
        {:else}
          <p class="empty">Sin actividad registrada todavía.</p>
        {/if}
      </section>

      <section>
        {@render diffHead()}
        {#each (changes?.files ?? []).slice(0, 8) as f (f.path)}{@render fileRow(f, false)}{/each}
        {#if (changes?.files.length ?? 0) > 8}
          <button class="more" onclick={() => (tab = "cambios")}>{changes!.files.length - 8} archivos más</button>
        {/if}
        {#if !changes?.files.length}<p class="empty">Sin cambios todavía</p>{/if}
      </section>
    </div>
  {/if}
</aside>

{#snippet diffHead()}
  <header class="dh">
    <span class="cap">Cambios</span>
    {#if changes?.files.length}
      <span class="stat"><span class="add">+{n(changes.added)}</span><span class="del">−{n(changes.removed)}</span><em>{changes.files.length} arch.</em></span>
    {/if}
  </header>
{/snippet}

{#snippet fileRow(f: { path: string; status: string; added: number; removed: number; binary: boolean }, full: boolean)}
  <button class="file" onclick={() => onOpenChange(f.path)} title={f.path}>
    <span class="st" data-s={f.status}>{f.status === "?" ? "A" : f.status}</span>
    <span class="fn"><span>{base(f.path)}</span>{#if full && dir(f.path)}<small>{dir(f.path)}</small>{/if}</span>
    {#if f.binary}<span class="ct dim">bin</span>
    {:else}<span class="ct"><span class:zero={!f.added} class="add">+{n(f.added)}</span>{#if f.removed}<span class="del">−{n(f.removed)}</span>{/if}</span>{/if}
  </button>
{/snippet}

<style>
  /* one surface, sections separated by hairlines — not a stack of rounded boxes */
  .insp { display: flex; flex-direction: column; min-height: 0; overflow: hidden; }
  .tabs { display: flex; gap: 18px; padding: 0 16px; border-bottom: 1px solid var(--line); flex: none; }
  .tabs button { position: relative; padding: 12px 0 10px; font-size: 12.5px; font-weight: 500; color: var(--text3); display: flex; align-items: center; gap: 6px; }
  .tabs button:hover { color: var(--text2); }
  .tabs button.on { color: var(--text); font-weight: 600; }
  .tabs button.on::after { content: ""; position: absolute; left: 0; right: 0; bottom: -1px; height: 2px; background: var(--text); border-radius: 2px; }
  .tabs i { font-style: normal; font-family: var(--mono); font-size: 10.5px; color: var(--text3); font-weight: 500; }
  .pane { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; }
  section { padding: 14px 16px 14px; border-bottom: 1px solid var(--line); }
  section:last-child { border-bottom: 0; }
  header { display: flex; align-items: baseline; justify-content: space-between; gap: 10px; margin-bottom: 10px; }
  .pane > header { padding: 14px 16px 0; }
  .cap { font-size: 10.5px; font-weight: 600; letter-spacing: .09em; text-transform: uppercase; color: var(--text3); }
  .num { font-family: var(--mono); font-size: 13px; font-weight: 600; color: var(--text); }
  .num em { font-style: normal; color: var(--text3); font-weight: 400; }
  .live { font-size: 10.5px; font-weight: 600; color: var(--done); display: inline-flex; align-items: center; gap: 5px; }
  .live::before { content: ""; width: 6px; height: 6px; border-radius: 50%; background: currentColor; animation: pulse 1.6s ease-in-out infinite; }
  @keyframes pulse { 50% { opacity: .35; } }
  .empty { font-size: 12px; color: var(--text3); line-height: 1.45; }
  .pane > .empty { padding: 14px 16px; }

  /* Progreso: a numbered sequence */
  .plan { list-style: none; display: flex; flex-direction: column; gap: 2px; }
  .plan li { display: grid; grid-template-columns: 22px 1fr; gap: 8px; align-items: start; padding: 4px 0; font-size: 12.5px; line-height: 1.4; color: var(--text2); }
  .step { font-family: var(--mono); font-size: 11px; color: var(--text3); text-align: right; padding-top: 1px; display: flex; justify-content: flex-end; }
  .plan li.ok .what { color: var(--text3); text-decoration: line-through; text-decoration-color: color-mix(in srgb, var(--text3) 60%, transparent); }
  .plan li.ok .step { color: var(--done); padding-top: 3px; }
  .plan li.now { color: var(--text); font-weight: 600; }
  .plan li.now .step { color: var(--working); font-weight: 600; }

  /* Actividad: time · verb · target */
  .log { list-style: none; display: flex; flex-direction: column; }
  .log li { display: grid; grid-template-columns: 34px auto 1fr auto; gap: 8px; align-items: baseline; padding: 4px 0; font-size: 12.5px; min-width: 0; }
  .log time { font-family: var(--mono); font-size: 10.5px; color: var(--text3); text-align: right; }
  .log b { font-weight: 600; color: var(--text2); }
  .log li[data-k="run"] b { color: var(--waiting); }
  .log li[data-k="edit"] b { color: var(--done); }
  .log li[data-k="read"] b { color: #7fb2ff; }
  .tgt { font-family: var(--mono); font-size: 11.5px; color: var(--text2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .rep { font-family: var(--mono); font-size: 10.5px; color: var(--text3); }

  /* Cambios: like git status --stat */
  .dh { margin-bottom: 8px; }
  .stat { display: flex; align-items: baseline; gap: 8px; font-family: var(--mono); font-size: 12px; font-weight: 600; }
  .stat em { font-style: normal; font-family: var(--font); font-weight: 400; font-size: 11px; color: var(--text3); }
  .file { width: 100%; display: grid; grid-template-columns: 14px 1fr auto; gap: 8px; align-items: baseline; padding: 4px 0; text-align: left; font-size: 12px; }
  .pane > .file { padding: 4px 16px; }
  .file:hover .fn span { color: var(--text); text-decoration: underline; text-decoration-color: var(--line2); text-underline-offset: 3px; }
  .st { font-family: var(--mono); font-size: 11px; font-weight: 600; color: #ffb340; }
  .st[data-s="A"], .st[data-s="?"] { color: var(--done); } .st[data-s="D"] { color: var(--danger); } .st[data-s="R"] { color: #7fb2ff; }
  .fn { min-width: 0; display: flex; flex-direction: column; }
  .fn span { font-family: var(--mono); font-size: 11.5px; color: var(--text2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .fn small { font-size: 10.5px; color: var(--text3); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .ct { font-family: var(--mono); font-size: 11px; display: flex; gap: 6px; justify-content: flex-end; white-space: nowrap; }
  .ct.dim { color: var(--text3); }
  .zero { opacity: .4; }
  .more { margin-top: 6px; font-size: 11.5px; color: var(--text3); text-decoration: underline; text-decoration-color: var(--line2); text-underline-offset: 3px; }
  .more:hover { color: var(--text2); }
</style>
