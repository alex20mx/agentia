<script lang="ts">
  // File viewer with line numbers (center pane); "Editar" turns it into a light editor (Ctrl+S saves).
  import { api, type FileContent } from "./api";
  import { Code2, Pencil, Save, X } from "@lucide/svelte";

  let { path, file, onEditor, onToast }: { path: string; file: string; onEditor: () => void; onToast?: (m: string) => void } = $props();
  let content = $state<FileContent | null>(null);
  let error = $state("");
  let editing = $state(false);
  let draft = $state("");
  let saving = $state(false);
  let area = $state<HTMLTextAreaElement | null>(null);

  $effect(() => {
    const p = path, f = file;
    content = null; error = ""; editing = false;
    api.readFile(p, f).then((c) => (content = c)).catch((e) => (error = String(e)));
  });
  const lines = $derived(content?.text.split("\n").slice(0, 20000) ?? []);
  const isImage = $derived(/\.(png|jpe?g|gif|webp|svg|ico)$/i.test(file));
  const dirty = $derived(editing && content !== null && draft !== content.text);
  const draftLines = $derived(editing ? draft.split("\n").length : 0);

  function startEdit() {
    if (!content) return;
    draft = content.text;
    editing = true;
    setTimeout(() => area?.focus(), 30);
  }
  async function save() {
    if (!content || saving) return;
    saving = true;
    try {
      await api.writeFile(path, file, draft);
      content = { ...content, text: draft, size: new Blob([draft]).size };
      onToast?.("Archivo guardado");
    } catch (e) { onToast?.(String(e)); } finally { saving = false; }
  }
  function cancel() {
    if (dirty && !confirm("¿Descartar los cambios sin guardar?")) return;
    editing = false;
  }
  function keys(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") { e.preventDefault(); save(); return; }
    if (e.key === "Tab" && area) {
      e.preventDefault();
      const { selectionStart: a, selectionEnd: b } = area;
      draft = draft.slice(0, a) + "  " + draft.slice(b);
      setTimeout(() => area && (area.selectionStart = area.selectionEnd = a + 2));
    }
  }
  let gutter = $state<HTMLDivElement | null>(null);
</script>

<div class="fv">
  <div class="fh"><span class="mono">{file}</span>
    {#if content}<span class="dim3">{(content.size / 1024).toFixed(1)} KB</span>{/if}
    {#if dirty}<span class="dot" title="Sin guardar">●</span>{/if}
    <span class="grow"></span>
    {#if editing}
      <button class="btn" onclick={cancel}><X size={13} />Cerrar edición</button>
      <button class="btn blue" disabled={!dirty || saving} onclick={save}><Save size={13} />{saving ? "Guardando…" : "Guardar"}</button>
    {:else}
      {#if content && !content.binary && !content.truncated}<button class="btn" onclick={startEdit}><Pencil size={13} />Editar</button>{/if}
      <button class="btn" onclick={onEditor}><Code2 size={13} />Abrir en editor</button>
    {/if}
  </div>
  {#if editing}
    <div class="ed mono">
      <div class="gut" bind:this={gutter}>{#each { length: draftLines } as _, i}<span>{i + 1}</span>{/each}</div>
      <textarea bind:this={area} bind:value={draft} spellcheck="false" onkeydown={keys}
        onscroll={() => { if (gutter && area) gutter.scrollTop = area.scrollTop; }}></textarea>
    </div>
  {:else}
    <div class="body mono">
      {#if error}<p class="msg">{error}</p>
      {:else if !content}<p class="msg dim3">Cargando…</p>
      {:else if content.binary}<p class="msg dim3">{isImage ? "Imagen" : "Archivo binario"} — ábrelo en tu editor para verlo.</p>
      {:else}
        {#each lines as l, i (i)}<div class="ln"><span class="no">{i + 1}</span><span class="tx">{l || " "}</span></div>{/each}
        {#if content.truncated}<p class="msg dim3">Archivo muy grande: se muestra el primer MB.</p>{/if}
      {/if}
    </div>
  {/if}
</div>

<style>
  .fv { flex: 1; min-height: 0; display: flex; flex-direction: column; margin: 8px 10px 10px; border: 1px solid var(--line2); border-radius: 12px; overflow: hidden; background: var(--term); }
  .fh { display: flex; align-items: center; gap: 10px; padding: 7px 10px 7px 14px; border-bottom: 1px solid var(--line); font-size: 12px; color: var(--text2); background: var(--s1); }
  .dot { color: var(--waiting); font-size: 10px; }
  .grow { flex: 1; }
  .body { flex: 1; overflow: auto; padding: 6px 0; font-size: 12.5px; line-height: 1.55; user-select: text; color: #d1d1d6; }
  .ln { display: flex; white-space: pre; }
  .no { width: 52px; flex: none; text-align: right; padding-right: 14px; color: #6e6e78; user-select: none; }
  .tx { padding-right: 14px; }
  .msg { padding: 24px; font-family: var(--font); }
  .ed { flex: 1; min-height: 0; display: flex; font-size: 12.5px; line-height: 1.55; }
  .gut { width: 52px; flex: none; overflow: hidden; padding: 6px 14px 6px 0; text-align: right; color: #6e6e78; user-select: none; display: flex; flex-direction: column; }
  textarea { flex: 1; resize: none; border: 0; outline: none; background: transparent; color: #e5e5ea; font: inherit; line-height: inherit; padding: 6px 14px 6px 0; white-space: pre; overflow: auto; tab-size: 2; caret-color: #64a8ff; user-select: text; }
</style>
