<script lang="ts">
  // First-run setup, step by step: default agent · theme · notifications · GitHub · first project.
  // Every step can be skipped; everything is changeable later in Ajustes.
  import { onMount } from "svelte";
  import { open as pickFolder } from "@tauri-apps/plugin-dialog";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
  import { api, type Settings } from "./api";
  import AgentLogo from "./AgentLogo.svelte";
  import { Check, X, ArrowRight, ArrowLeft, FolderPlus, Download, Bell, GitPullRequest, ExternalLink } from "@lucide/svelte";

  let { settings, theme, onTheme, onDone, onToast }: {
    settings: Settings; theme: string; onTheme: (t: string) => void; onDone: () => void; onToast: (m: string) => void;
  } = $props();

  type Tool = { id: string; name: string; installed: boolean; version: string; install_url: string };
  type Env = { os: string; git: Tool; gh: Tool; gh_logged_in: boolean; agents: Tool[]; orca_found: boolean };

  const STEPS = [
    { id: "agente", title: "Elige tu agente", sub: "Agentia funciona con los agentes de terminal que ya usas. ¿Cuál vas a usar más?" },
    { id: "tema", title: "Hazla tuya", sub: "Puedes cambiarlo cuando quieras en el botón de la paleta." },
    { id: "avisos", title: "Que te avise", sub: "Te avisamos cuando un agente termina o necesita tu permiso, aunque estés en otra ventana." },
    { id: "github", title: "Conecta GitHub", sub: "Para hacer push y crear Pull Requests sin salir de la app. Es opcional." },
    { id: "proyecto", title: "Tu primer proyecto", sub: "Agrega la carpeta de un repositorio (o cualquier carpeta) para empezar a crear tareas." },
  ];
  let step = $state(0);
  let env = $state<Env | null>(null);
  let agent = $state(settings.default_agent || "claude");
  let notif = $state<"?" | "si" | "no">("?");
  let added = $state(0);

  onMount(async () => {
    try { env = await api.envCheck(); } catch {}
    try { notif = (await isPermissionGranted()) ? "si" : "?"; } catch {}
    // preselect an installed agent if the default isn't installed
    if (env && !env.agents.find((a) => a.id === agent)?.installed) {
      const first = env.agents.find((a) => a.installed);
      if (first) agent = first.id;
    }
  });

  const THEMES = [
    { id: "grafito", name: "Grafito", bg: "#1c1c1e", card: "#2c2c2e" },
    { id: "medianoche", name: "Medianoche", bg: "#0e1220", card: "#1c2236" },
    { id: "negro", name: "Negro", bg: "#030304", card: "#16161a" },
    { id: "claro", name: "Claro", bg: "#ececf0", card: "#ffffff" },
  ];

  async function next() {
    if (STEPS[step].id === "agente") await api.saveSettings({ ...settings, default_agent: agent }).catch(() => {});
    if (step < STEPS.length - 1) step++;
    else finish();
  }
  function finish() {
    try { localStorage.setItem("agentia-onboarded", "1"); } catch {}
    onDone();
  }
  async function askNotif() {
    try {
      const ok = (await isPermissionGranted()) || (await requestPermission()) === "granted";
      notif = ok ? "si" : "no";
      if (ok) sendNotification({ title: "Agentia", body: "¡Listo! Así te avisaremos cuando un agente termine." });
    } catch { notif = "no"; }
  }
  async function importOrca() {
    try { const n = await api.importOrca(); added += n; onToast(n ? `${n} proyectos importados de Orca` : "Ya tenías tus proyectos de Orca"); }
    catch (e) { onToast(String(e)); }
  }
  async function addFolder() {
    const dir = await pickFolder({ directory: true, title: "Elige la carpeta del proyecto" });
    if (!dir || Array.isArray(dir)) return;
    try { await api.addProject(dir); added++; onToast("Proyecto agregado"); } catch (e) { onToast(String(e)); }
  }
</script>

<div class="wel">
  <div class="card box">
    <header>
      <img src="/agentia-icon.svg" alt="" width="40" height="40" />
      <div class="dots">
        {#each STEPS as s, i}<button class:on={i === step} class:done={i < step} onclick={() => (step = i)} aria-label={s.title}></button>{/each}
      </div>
      <button class="skip" onclick={finish}>Configurar después</button>
    </header>

    <h1>{STEPS[step].title}</h1>
    <p class="sub">{STEPS[step].sub}</p>

    <div class="body">
      {#if STEPS[step].id === "agente"}
        <div class="grid">
          {#each env?.agents ?? [] as a (a.id)}
            <button class="pick" class:on={agent === a.id} onclick={() => (agent = a.id)}>
              <span class="lg"><AgentLogo id={a.id} size={26} /></span>
              <b>{a.name}</b>
              {#if a.installed}<span class="ok"><Check size={12} />Instalado{a.version && a.version !== "instalado" ? ` · ${a.version}` : ""}</span>
              {:else}<span class="no">No instalado · <span class="lnk" role="link" tabindex="0" onclick={(e) => { e.stopPropagation(); openUrl(a.install_url); }} onkeydown={() => {}}>cómo instalarlo</span></span>{/if}
            </button>
          {/each}
          {#if !env}<p class="dim3">Buscando agentes instalados…</p>{/if}
        </div>
        {#if env && !env.git.installed}
          <div class="warn"><X size={14} /> No encontré <b>git</b>. Agentia lo necesita para las ramas de cada tarea.
            <button class="btn" onclick={() => openUrl(env!.git.install_url)}>Instalar git <ExternalLink size={12} /></button></div>
        {/if}
        <p class="note dim3">Sin API keys: Agentia abre el programa oficial de cada agente, que usa la sesión que ya tienes iniciada.</p>

      {:else if STEPS[step].id === "tema"}
        <div class="themes">
          {#each THEMES as t (t.id)}
            <button class="tcard" class:on={theme === t.id} onclick={() => onTheme(t.id)}>
              <span class="prev" style="background:{t.bg}">
                <i style="background:{t.card}"></i><i style="background:{t.card};flex:2"></i>
              </span>
              <b>{t.name}</b>
            </button>
          {/each}
        </div>

      {:else if STEPS[step].id === "avisos"}
        <div class="center">
          <div class="big"><Bell size={34} /></div>
          {#if notif === "si"}<p class="ok big2"><Check size={16} /> Avisos activados</p>
          {:else}<button class="btn blue" onclick={askNotif}><Bell size={14} />Activar avisos</button>
            {#if notif === "no"}<p class="dim3">Tu sistema no dio permiso; puedes activarlo en sus ajustes de notificaciones.</p>{/if}{/if}
          <p class="dim3">Además, la bandeja <b>"Te necesita"</b> te deja contestar Sí / No sin abrir la terminal.</p>
        </div>

      {:else if STEPS[step].id === "github"}
        <div class="center">
          <div class="big"><GitPullRequest size={34} /></div>
          {#if env?.gh.installed && env.gh_logged_in}<p class="ok big2"><Check size={16} /> GitHub conectado</p>
          {:else if env?.gh.installed}
            <p>Tienes GitHub CLI. Solo falta iniciar sesión: abre una terminal y escribe</p>
            <code>gh auth login</code>
          {:else}
            <p>Instala <b>GitHub CLI</b> y luego inicia sesión con <code>gh auth login</code>.</p>
            <button class="btn" onclick={() => openUrl("https://cli.github.com")}>Descargar GitHub CLI <ExternalLink size={12} /></button>
          {/if}
          <p class="dim3">Si no usas GitHub, sáltalo: todo lo demás funciona igual.</p>
        </div>

      {:else}
        <div class="center">
          {#if env?.orca_found}
            <button class="btn blue wide" onclick={importOrca}><Download size={14} />Importar mis proyectos de Orca</button>
          {/if}
          <button class="btn wide" onclick={addFolder}><FolderPlus size={14} />Agregar una carpeta</button>
          {#if added}<p class="ok"><Check size={14} /> {added} proyecto{added === 1 ? "" : "s"} listo{added === 1 ? "" : "s"}</p>{/if}
          <p class="dim3">Puede ser un repositorio git (cada tarea tendrá su propia rama) o una carpeta normal.</p>
        </div>
      {/if}
    </div>

    <footer>
      {#if step > 0}<button class="btn" onclick={() => step--}><ArrowLeft size={14} />Atrás</button>{/if}
      <span class="grow"></span>
      <button class="btn blue" onclick={next}>{step === STEPS.length - 1 ? "Empezar" : "Siguiente"}<ArrowRight size={14} /></button>
    </footer>
  </div>
</div>

<style>
  .wel { position: fixed; inset: 0; z-index: 40; background: var(--bg); display: flex; align-items: center; justify-content: center; padding: 24px;
    background-image: radial-gradient(60% 50% at 20% 0%, color-mix(in srgb, var(--claude) 14%, transparent), transparent 70%),
      radial-gradient(50% 50% at 100% 100%, color-mix(in srgb, var(--working) 12%, transparent), transparent 70%); }
  .box { width: min(720px, 100%); padding: 22px 26px; display: flex; flex-direction: column; gap: 6px; box-shadow: 0 30px 80px #0008; }
  header { display: flex; align-items: center; gap: 14px; margin-bottom: 12px; }
  .dots { display: flex; gap: 6px; flex: 1; justify-content: center; }
  .dots button { width: 8px; height: 8px; border-radius: 4px; background: var(--line2); }
  .dots button.done { background: var(--text3); }
  .dots button.on { width: 22px; background: var(--working); }
  .skip { font-size: 12px; color: var(--text3); font-weight: 600; }
  .skip:hover { color: var(--text); }
  h1 { font-family: var(--display); font-size: 26px; letter-spacing: -.4px; }
  .sub { color: var(--text2); font-size: 13.5px; line-height: 1.45; margin-bottom: 14px; }
  .body { min-height: 260px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .pick { display: flex; flex-direction: column; align-items: flex-start; gap: 6px; padding: 14px; border-radius: 14px; background: var(--s2); border: 1px solid var(--line2); text-align: left; }
  .pick:hover { border-color: var(--text3); }
  .pick.on { border-color: var(--working); box-shadow: 0 0 0 1px var(--working) inset; }
  .lg { width: 40px; height: 40px; border-radius: 11px; background: var(--s3); display: flex; align-items: center; justify-content: center; }
  .pick b { font-size: 14px; }
  .ok { color: var(--done); font-size: 12px; font-weight: 700; display: inline-flex; align-items: center; gap: 4px; }
  .no { color: var(--text3); font-size: 12px; }
  .lnk { color: var(--working); text-decoration: underline; cursor: pointer; }
  .warn { margin-top: 12px; display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 10px 12px; border-radius: 10px; font-size: 12.5px;
    background: color-mix(in srgb, var(--danger) 12%, transparent); border: 1px solid color-mix(in srgb, var(--danger) 35%, transparent); }
  .note { margin-top: 14px; font-size: 12px; }
  .themes { display: grid; grid-template-columns: repeat(4, 1fr); gap: 10px; }
  .tcard { display: flex; flex-direction: column; gap: 8px; padding: 8px; border-radius: 14px; border: 1px solid var(--line2); background: var(--s2); }
  .tcard.on { border-color: var(--working); box-shadow: 0 0 0 1px var(--working) inset; }
  .prev { height: 90px; border-radius: 9px; display: flex; gap: 6px; padding: 8px; border: 1px solid #ffffff18; }
  .prev i { flex: 1; border-radius: 6px; }
  .tcard b { font-size: 12.5px; }
  .center { display: flex; flex-direction: column; align-items: center; text-align: center; gap: 12px; padding-top: 10px; }
  .center p { max-width: 460px; line-height: 1.5; font-size: 13px; }
  .big { width: 72px; height: 72px; border-radius: 20px; background: var(--s3); display: flex; align-items: center; justify-content: center; color: var(--text2); }
  .big2 { font-size: 14px; }
  code { font-family: var(--mono); background: var(--s3); padding: 6px 12px; border-radius: 8px; user-select: text; }
  .wide { min-width: 300px; justify-content: center; height: 38px; }
  footer { display: flex; align-items: center; gap: 8px; margin-top: 14px; padding-top: 14px; border-top: 1px solid var(--line); }
  .grow { flex: 1; }
</style>
