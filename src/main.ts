import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { accent2Hex, accentHex, applyTheme, COLOR_PRESETS, DEFAULT_THEME, initTheme, saveTheme, setCustomWallpaperUrl, type SidebarStyle, type ThemeState } from './ui/theme';
import { refreshViewport, scaleReadout } from './ui/scale';
import { hydrateIcons, icon } from './ui/icons';
import { renderMarkdown } from './ui/markdown';
import { safeImgUrl } from './ui/url';
import { applyI18n, detectSystemLang, getLang, LOCALES, localeInfo, normalizeLang, t, tf, type Lang } from './ui/i18n';
import { flagSvg } from './ui/flags';
import { renderCapeBanner, renderSkinPortrait, SkinViewer3D, type SkinModel } from './ui/skin3d';
import { CAPE_PRESETS, SKIN_PRESETS, WALLPAPER_PRESETS } from './ui/wardrobeData';

interface Profile{ id:string; name:string; mc_version:string; version_id:string; loader:string }
interface LoaderBuild{ version:string; stable:boolean; recommended:boolean; latest:boolean }
interface VersionRow{ id:string; type:string; releaseTime:string; installed:boolean }
interface Account{ id:string; name:string; uuid:string; kind:string; active:boolean }
interface Settings{ ram_gb:number;ram_auto?:boolean;jvm_args:string;java_path:string;isolate_profiles:boolean;setup_done:boolean;resolution:[number,number]|null;fullscreen:boolean;discord_rpc:boolean;discord_app_id?:string;language:string;active_profile:string|null;active_account:string|null;perf_jvm?:boolean;perf_gpu_env?:boolean;perf_priority?:boolean;perf_mc_options?:boolean;perf_mc_options_applied?:boolean;perf_win_gpu_pref?:boolean;perf_win_gpu_written?:string[];perf_ultra?:boolean;perf_ultra_backup?:McOptions|null;last_renderer?:string|null;hw_accel?:boolean;perf_gc_mode?:string;perf_gc_pause_ms?:number;perf_xms_mode?:string;perf_str_dedup?:boolean;perf_compact_headers?:boolean;perf_shader_cache_gb?:number;perf_glthread?:boolean;perf_prime_mode?:string;perf_on_launch?:string;bridge_enabled?:boolean;bridge_telemetry?:boolean;bridge_interval_ms?:number;bridge_ingame_ui?:boolean;bridge_hot_skin?:boolean;bridge_hd_skins?:boolean;bridge_auto_gc?:boolean;skin_p2p_sync?:boolean }
interface TelemetrySample{ ts_ms:number;fps:number;fps_1pct_low:number;fps_01pct_low:number;avg_frame_ms:number;max_spike_ms:number;stutters_33ms:number;heap_used_mb:number;heap_committed_mb:number;heap_max_mb:number;non_heap_mb:number;alloc_rate_mbs:number;gc_name:string;gc_count_delta:number;gc_pause_ms_delta:number;jvm_cpu_pct:number;live_threads:number;gl_renderer:string;scene:string }
interface SessionPerfSummary{ profile:string;mc_version:string;loader:string;duration_secs:number;sample_count:number;avg_fps:number;avg_1pct_low:number;avg_01pct_low:number;peak_heap_mb:number;heap_max_mb:number;avg_alloc_rate_mbs:number;total_gc_count:number;total_gc_pause_ms:number;total_stutters:number;gc_name:string;gl_renderer:string }
interface BridgeStatus{ connected:boolean;skin_gen:number;latest:TelemetrySample|null;history:TelemetrySample[];last_summary:SessionPerfSummary|null }
interface EnvCheck{ data_dir_ok:boolean; game_dir_ok:boolean; java21_ready:boolean; java17_ready:boolean; total_ram_gb:number; max_ram_gb:number; recommended_ram_gb:number; has_account:boolean; os:string; arch:string }
interface SystemInfo{ os:string; arch:string; version:string; total_ram_gb:number; max_ram_gb:number; game_dir:string; game_dir_display:string; data_dir_display:string }
interface CrashDiagnosis{ code:string; severity:'error'|'warn'|'ok'; title:string; summary:string; fix:string; evidence:string[]; action_id?:string|null; action_label?:string|null }
interface LogResponse{ exists:boolean; path:string; display_path:string; total_lines?:number; error_count?:number; warn_count?:number; diagnosis?:CrashDiagnosis; content:string }

const $=<T extends HTMLElement=HTMLElement>(id:string)=>document.getElementById(id) as T;
const esc=(v:string)=>v.replace(/[&<>"']/g,ch=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[ch]||ch));
const hasTauri=typeof (window as any).__TAURI_INTERNALS__!=='undefined';
if((import.meta as any).env?.PROD){
  document.addEventListener('contextmenu',e=>{
    const el=e.target as HTMLElement|null;
    if(el?.closest('input,textarea'))return;
    e.preventDefault();
  },{capture:true});
  document.addEventListener('keydown',e=>{
    const k=e.key.toLowerCase();
    const ctrlOrMeta=e.ctrlKey||e.metaKey;
    if(e.key==='F12'||(ctrlOrMeta&&e.shiftKey&&(k==='i'||k==='j'||k==='c'))||(e.metaKey&&e.altKey&&(k==='i'||k==='j'||k==='c'||k==='u'))||(ctrlOrMeta&&k==='u')){
      e.preventDefault();
      e.stopPropagation();
    }
  },{capture:true});
}
let profiles:Profile[]=[];let versions:VersionRow[]=[];let accounts:Account[]=[];let settings:Settings|null=null;let running=false;let selectedLoader='vanilla';let selectedMc='';
let pickedBuild='';      // build chosen for a loader that isn't installed yet
let pickedFor='';
let lvState:{loader:string;mc:string;builds:LoaderBuild[];pick:string}|null=null;
const buildCache=new Map<string,LoaderBuild[]|'loading'|'error'>();
let sysInfo:SystemInfo={os:'linux',arch:'x86_64',version:'0.2.2-beta',total_ram_gb:16,max_ram_gb:12,game_dir:'~/.minecraft',game_dir_display:'~/.minecraft',data_dir_display:'~/.rimelauncher'};
let verTypeFilter:'release'|'installed'|'snapshot'|'old'='release';
let toastTimer:any;let confirmResolve:((v:boolean)=>void)|null=null;let toastAction:(()=>void)|null=null;


function toast(msg:string,error=false,ms=2600,action?:{label:string;onClick:()=>void}){
  const el=$('toast');
  toastAction=action?.onClick||null;
  el.textContent=msg;
  if(action){
    el.append(' ');
    const btn=document.createElement('button');
    btn.type='button';
    btn.className='toast-undo';
    btn.dataset.toastAction='';
    btn.textContent=action.label;
    el.appendChild(btn);
  }
  el.className='toast show'+(error?' err':'')+(action?' action':'');
  clearTimeout(toastTimer);
  toastTimer=setTimeout(()=>{el.className='toast';toastAction=null},ms);
}
$('toast')?.addEventListener('click',e=>{const b=(e.target as HTMLElement).closest<HTMLElement>('[data-toast-action]');if(b&&toastAction){clearTimeout(toastTimer);const run=toastAction;$('toast').className='toast';toastAction=null;run()}});
function activeProfile(){return settings?.active_profile?profiles.find(p=>p.id===settings?.active_profile)||null:profiles[0]||null}
function activeAccount(){return accounts.find(a=>a.active)||null}

// Guard all <img> elements: retry logo.png relative path once if needed, and hide broken remote thumbnails cleanly
document.addEventListener('error', (e) => {
  const img = e.target;
  if (!(img instanceof HTMLImageElement)) return;
  const src = img.getAttribute('src') || '';
  if (src === '/logo.png' && !img.dataset.logoRetried) {
    img.dataset.logoRetried = '1';
    img.src = 'logo.png';
    return;
  }
  if (src.startsWith('http://') || src.startsWith('https://')) {
    img.style.visibility = 'hidden';
  }
}, true);

// Window controls - guarded so the UI still boots in a plain browser
// (no Tauri runtime) instead of dying on a top-level throw.
let win: ReturnType<typeof getCurrentWindow> | null = null;
try { win = getCurrentWindow(); } catch { win = null; }
/* luôn đưa cửa sổ vào giữa màn hình lúc mở (kể cả khi config center bị bỏ qua) */
if(win) void win.center().catch(()=>{});
$('winMin')?.addEventListener('click',()=>void win?.minimize());
$('winMax')?.addEventListener('click',()=>void win?.toggleMaximize());

let allowWindowClose = false;
let confirmCloseOpen = false;
async function requestAppClose(){
  if(allowWindowClose){
    try{ await win?.destroy(); }catch{ await win?.close(); }
    return;
  }
  if(confirmCloseOpen) return;
  confirmCloseOpen = true;
  const msg = (installingTarget || launchingBusy)
    ? t('quit_confirm_msg_busy')
    : running
      ? t('quit_confirm_msg_running')
      : t('quit_confirm_msg');
  const ok = await showConfirm(t('quit_confirm_title'), msg, t('quit_confirm_btn'), true);
  confirmCloseOpen = false;
  if(!ok) return;
  allowWindowClose = true;
  try{
    await win?.destroy();
  }catch{
    try{ await win?.close(); }catch{/* ignore */}
  }
}
$('winClose')?.addEventListener('click',()=>void requestAppClose());
if(win) void win.onCloseRequested((ev)=>{
  if(allowWindowClose) return;
  ev.preventDefault();
  void requestAppClose();
});
// square corners while maximized, rounded when windowed
if(win)void win.listen('tauri://resize',async()=>{
  try{
    const max=await win?.isMaximized();
    document.documentElement.classList.toggle('maximized',!!max);
  }catch{/* ignore */}
});

const nav=document.querySelectorAll<HTMLButtonElement>('#nav button');
function goPage(page:string){
  nav.forEach(b=>b.classList.toggle('active',b.dataset.page===page));
  document.querySelectorAll<HTMLElement>('.page').forEach(p=>{
    const on=p.id===`page-${page}`;
    p.classList.toggle('active',on);
    /* reset scroll - nếu không, quay lại trang cũ sẽ thấy giữa chừng và tưởng
       UI bị khuyết/mất phần đầu */
    if(on)p.scrollTop=0;
  });
  if(page==='library'){void refreshLib(libType);startLibAuto();const g=$('libGrid');if(g)g.scrollTop=0}
  else stopLibAuto();
  if(page==='versions')renderVers();
  if(page==='discover'){syncDiscContextPill();void ensureCatalogLoaded();}
  if(page==='wardrobe'){ensureWardrobeViewer()?.setActive(true);void refreshWardrobe();}
  else wardrobeViewer?.setActive(false);
  if(page==='settings'){
    renderBridgeLive();
    if(document.querySelector('.set-pane[data-pane="look"]')?.classList.contains('active')){
      void ensureAllCustomWallpapersLoaded();
      renderWallpaperGrid(true);
    }
  }
  if(page==='servers'||page==='home')startSrvAuto();else stopSrvAuto();
}
nav.forEach(b=>b.addEventListener('click',()=>goPage(b.dataset.page||'home')));

const setNav=document.querySelectorAll<HTMLButtonElement>('#setNav button');
function goSection(sec:string){
  setNav.forEach(b=>b.classList.toggle('active',b.dataset.sec===sec));
  document.querySelectorAll<HTMLElement>('.set-pane').forEach(p=>p.classList.toggle('active',p.dataset.pane===sec));
  if(sec==='minecraft')void loadMcOptions();
  if(sec==='perf'){void loadMcOptions();void refreshPerfPreview();renderBridgeLive();}
  if(sec==='look'){void ensureAllCustomWallpapersLoaded();renderWallpaperGrid(true);}
  const panes=document.querySelector<HTMLElement>('.set-panes');
  if(panes)panes.scrollTop=0;
  const active=document.querySelector<HTMLElement>('.set-pane.active');
  if(active)active.scrollTop=0;
}
setNav.forEach(b=>b.addEventListener('click',()=>goSection(b.dataset.sec||'gameplay')));


/* home shortcuts -> library tabs */
function goLibTab(tab:string){setLibTab(tab)}
function openLibrary(tab:string){goPage('library');goLibTab(tab)}
$('heroAccChip')?.addEventListener('click',()=>goPage('account'));
// donate: show QR directly - app phía sau vẫn tương tác, không nền mờ
function openDonate(){$('donateOverlay').classList.add('open')}
function closeDonate(){
  $('donateOverlay').classList.remove('open');
  /* reset trọn vẹn trạng thái cảm ơn - đóng sớm bằng Escape/✕ không để lại
     'thanks' trên modal (nếu không, mở lại modal sẽ thấy QR mờ ẩn) */
  clearTimeout(thanksFade);clearTimeout(thanksClose);
  const t=$('dmThanks');
  t.classList.remove('show');t.hidden=true;
  $('donateModal')?.classList.remove('thanks');
  const box=t.querySelector('.dm-hearts');if(box)box.innerHTML='';
}
document.querySelectorAll<HTMLButtonElement>('[data-donate],#donateBtn').forEach(b=>b.addEventListener('click',openDonate));
/* community link - sidebar chip */
$('joinDiscord')?.addEventListener('click',()=>{
  void invoke('open_url',{url:'https://discord.gg/ZSZ3AWZhTj'}).catch(err=>toast(String(err),true));
});
$('donateClose')?.addEventListener('click',closeDonate);
$('donateCancel')?.addEventListener('click',closeDonate);
$('dmThanksClose')?.addEventListener('click',closeDonate);
$('donateOverlay')?.addEventListener('click',e=>{
  if(e.target===$('donateOverlay')&&!$('donateModal')?.classList.contains('thanks'))closeDonate();
});
/* âm thanh cảm ơn - hợp âm chuông pha lê Cmaj9 ấm & trong, tổng hợp bằng WebAudio */
function playThanksChime(){
  try{
    const Ctx=(window as any).AudioContext||(window as any).webkitAudioContext;
    if(!Ctx)return;
    const ctx=new Ctx();
    const now=ctx.currentTime;
    const master=ctx.createGain();
    master.gain.setValueAtTime(0.85,now);
    const filter=ctx.createBiquadFilter();
    filter.type='lowpass';
    filter.frequency.setValueAtTime(4200,now);
    master.connect(filter);
    filter.connect(ctx.destination);
    // C5 - G5 - B5 - D6 - E6 (ấm, sáng, ngân nhẹ)
    const notes:[number,number,number,number][]=[
      [523.25,0.00,0.13,0.90],
      [783.99,0.07,0.11,0.95],
      [987.77,0.14,0.10,1.05],
      [1174.66,0.21,0.09,1.15],
      [1318.51,0.29,0.11,1.35],
    ];
    for(const [f,delay,peak,dur] of notes){
      const o1=ctx.createOscillator();
      const o2=ctx.createOscillator();
      const g=ctx.createGain();
      o1.type='sine';
      o2.type='triangle';
      o1.frequency.setValueAtTime(f,now+delay);
      o2.frequency.setValueAtTime(f*2,now+delay);
      const g2=ctx.createGain();
      g2.gain.setValueAtTime(0.16,now+delay);
      g.gain.setValueAtTime(0.0001,now+delay);
      g.gain.linearRampToValueAtTime(peak,now+delay+0.015);
      g.gain.exponentialRampToValueAtTime(0.0001,now+delay+dur);
      o1.connect(g);
      o2.connect(g2);
      g2.connect(g);
      g.connect(master);
      o1.start(now+delay);
      o2.start(now+delay);
      o1.stop(now+delay+dur+0.05);
      o2.stop(now+delay+dur+0.05);
    }
    window.setTimeout(()=>void ctx.close(),2200);
  }catch{/* âm thanh là phụ - không bao giờ chặn cảm ơn */}
}
/* "Đã ủng hộ" - khoảnh khắc cảm ơn: check vẽ tròn, trái tim + bông tuyết bay
   lên, rồi mờ dần và tự đóng sau khi animation chạy trọn vẹn. */
let thanksFade:any;let thanksClose:any;
function spawnThanksBurst(t:HTMLElement){
  const box=t.querySelector<HTMLDivElement>('.dm-hearts');
  if(!box)return;
  box.innerHTML='';
  if(window.matchMedia?.('(prefers-reduced-motion: reduce)').matches)return;
  const colors=['var(--acc-bright)','#ffffff','#ff9db6','#ff7a9c'];
  const HEART='<svg viewBox="0 0 32 30" aria-hidden="true"><path d="M23.6 0c-3.4 0-6.3 2.7-7.6 5.6C14.7 2.7 11.8 0 8.4 0 3.8 0 0 3.8 0 8.4c0 9.4 9.5 11.9 16 21.6 6.5-9.7 16-12.2 16-21.6C32 3.8 28.2 0 23.6 0z" fill="currentColor"/></svg>';
  /* bông tuyết 6 cánh - cùng ngôn ngữ RimeLauncher */
  const FLAKE='<svg viewBox="0 0 24 24" aria-hidden="true"><g stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"><path d="M12 2v20"/><path d="M12 2v20" transform="rotate(60 12 12)"/><path d="M12 2v20" transform="rotate(120 12 12)"/></g></svg>';
  /* hạt lấp lánh 4 cánh */
  const SPARK='<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 2c1 5.4 4.6 9 10 10-5.4 1-9 4.6-10 10-1-5.4-4.6-9-10-10 5.4-1 9-4.6 10-10z" fill="currentColor"/></svg>';
  const piece=(kind:string,colorsIndex:number)=>{
    const s=document.createElement('i');
    s.classList.add(kind);
    s.style.setProperty('--x',`${(5+Math.random()*90).toFixed(1)}%`);
    s.style.setProperty('--s',`${(kind==='dot'?5+Math.random()*5:kind==='flake'?8+Math.random()*7:9+Math.random()*13).toFixed(0)}px`);
    s.style.setProperty('--c',colors[colorsIndex%colors.length]);
    s.style.setProperty('--dx',`${((Math.random()-0.5)*110).toFixed(0)}px`);
    s.style.setProperty('--dy',`${(110+Math.random()*130).toFixed(0)}px`);
    s.style.setProperty('--d',`${(1.4+Math.random()*1.2).toFixed(2)}s`);
    s.style.setProperty('--w',`${(Math.random()*0.8).toFixed(2)}s`);
    s.style.setProperty('--k',(0.9+Math.random()*0.6).toFixed(2));
    s.style.setProperty('--r',`${((Math.random()-0.5)*(kind==='flake'?90:24)).toFixed(0)}deg`);
    s.style.setProperty('--rk',`${((Math.random()-0.5)*160).toFixed(0)}deg`);
    s.innerHTML=kind==='flake'?FLAKE:kind==='dot'?SPARK:HEART;
    box.appendChild(s);
  };
  for(let i=0;i<22;i++)piece('heart',i);
  for(let i=0;i<12;i++)piece('flake',i+1);
  for(let i=0;i<10;i++)piece('dot',i+2);
  window.setTimeout(()=>{box.innerHTML=''},6500);
}
function showThanks(){
  const t=$('dmThanks');
  const modal=$('donateModal');
  if(!t){closeDonate();return}
  clearTimeout(thanksFade);clearTimeout(thanksClose);
  t.hidden=false;
  modal?.classList.add('thanks');
  t.classList.add('show');
  spawnThanksBurst(t);
  playThanksChime();
  const reduced=!!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  thanksFade=setTimeout(()=>t.classList.remove('show'),reduced?8000:11500);
  thanksClose=setTimeout(()=>closeDonate(),reduced?8300:11850);
}
$('donateDone')?.addEventListener('click',showThanks);
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&$('donateOverlay').classList.contains('open'))closeDonate()});
$('accCurrentUuid')?.addEventListener('click',()=>{const a=activeAccount();if(!a)return;void navigator.clipboard?.writeText(a.uuid).then(()=>toast(t('acc_uuid_copied'))).catch(()=>{})});
document.querySelectorAll<HTMLButtonElement>('.quick-card[data-tab]').forEach(b=>b.addEventListener('click',()=>openLibrary(b.dataset.tab||'mods')));

let installingTarget:{loader:string;mc:string}|null=null;
let launchingBusy=false;
let installPct=0;
let installSub='';

function fmtBytes(n:number):string{
  if(n<1048576)return `${Math.max(1,Math.round(n/1024))} KB`;
  return `${(n/1048576).toFixed(1)} MB`;
}
function fmtSpeed(bps?:number):string{
  if(!bps||bps<=0)return '';
  if(bps>=102400)return `${(bps/1048576).toFixed(1)} MB/s`;
  return `${Math.max(1,Math.round(bps/1024))} KB/s`;
}
function fmtEta(remBytes:number,bps?:number):string{
  if(!bps||bps<=0||remBytes<=0)return '';
  const sec=Math.ceil(remBytes/bps);
  return sec>=60?`~${Math.ceil(sec/60)}m`:`~${sec}s`;
}

function setBar(indeterminate=false,pct=0,text=''){const b=$('barFill');b.classList.toggle('indet',indeterminate);b.style.width=indeterminate?'100%':`${pct}%`; $('barPct').textContent=text}
function resetBar(){
  const b=$('barFill');b.classList.remove('indet');b.style.width='0%';$('barPct').textContent='';
  installingTarget=null;launchingBusy=false;installPct=0;installSub='';
  renderHero();renderVers();
}

const headCache=new Map<string,string>();
function cropHead(src:string):Promise<string>{return new Promise(res=>{const img=new Image();img.onload=()=>{try{
  if(!img.naturalWidth||!img.naturalHeight){res('');return}
  const s=Math.max(1,img.naturalWidth/64);
  const outSz=Math.min(64,Math.max(8,Math.round(8*s)));
  const c=document.createElement('canvas');c.width=outSz;c.height=outSz;const g=c.getContext('2d');
  if(!g){res('');return}
  g.imageSmoothingEnabled=false;
  g.drawImage(img,8*s,8*s,8*s,8*s,0,0,outSz,outSz);
  g.drawImage(img,40*s,8*s,8*s,8*s,0,0,outSz,outSz);
  const url=c.toDataURL();
  // an empty/blank canvas yields "data:," or a tiny payload - treat as failure
  res(url.length>60?url:'')
}catch{res('')}};img.onerror=()=>res('');img.src=src})}
async function accountHead(a:Account):Promise<string>{const hit=headCache.get(a.id);if(hit!==undefined)return hit;let out='';try{const tex=await invoke<string|null>('skin_texture',{name:a.name});if(tex)out=await cropHead(tex)}catch{}headCache.set(a.id,out);return out}
/** Fallback avatar - mặt Steve pixel mặc định của Minecraft. */
const defaultFace='<svg width="30" height="30" viewBox="0 0 8 8" shape-rendering="crispEdges"><rect width="8" height="3" fill="#3a2a18"/><rect y="3" width="8" height="5" fill="#b5865f"/><rect x="1" y="4" width="1" height="1" fill="#fff"/><rect x="2" y="4" width="1" height="1" fill="#4a3fbf"/><rect x="5" y="4" width="1" height="1" fill="#4a3fbf"/><rect x="6" y="4" width="1" height="1" fill="#fff"/><rect x="3" y="6" width="2" height="1" fill="#8a6244"/></svg>';
async function paintHeads(){
  const a=activeAccount();
  const side=$('accountBtn')?.querySelector<HTMLElement>('.ava');
  const big=$('accBigAva');
  const heroHead=$('heroAccHead');
  const h=a?await accountHead(a):'';
  if(side){side.classList.toggle('skin',!!h);side.innerHTML=h?`<img src="${h}" alt="">`:defaultFace}
  if(big){big.classList.toggle('skin',!!h);big.innerHTML=h?`<img src="${h}" alt="">`:(a?`<span>${esc(a.name[0]?.toUpperCase()||'?')}</span>`:'')}
  if(heroHead){
    heroHead.classList.toggle('skin',!!h);
    heroHead.classList.toggle('on',!!a);
    heroHead.innerHTML=h?`<img src="${h}" alt="">`:defaultFace;
  }
  const skinBox=$('accSkinActions');if(skinBox)skinBox.hidden=!a;
  const resetBtn=$('accSkinReset');if(resetBtn)resetBtn.hidden=!h;
}

/* account chip -> account page */
$('accountBtn')?.addEventListener('click',()=>goPage('account'));
function accountKindLabel(a:Account|null){return a?.kind==='msa'?t('label_msa'):t('acc_tab_local')}
function renderAccCurrent(){
  const a=activeAccount();
  $('accCurrentName').textContent=a?a.name:t('acc_not_logged');
  $('accCurrentKind').textContent=a?(a.kind==='msa'?t('acc_msa_kind'):t('acc_offline_kind')):t('acc_add_hint');
  $('accCurrentUuid').textContent=a?a.uuid:'';
  $('accCurrent').classList.toggle('empty',!a);
  $('heroAccName').textContent=a?a.name:t('acc_not_logged');
  $('heroAccHead')?.classList.toggle('on',!!a);
}
function renderAccount(){const a=activeAccount();$('accName').textContent=a?a.name:t('acc_not_logged');$('accBadge').textContent=accountKindLabel(a);renderAccCurrent();renderHero();void paintHeads();}
/* PLAY launches the current selection (platform + version), not the active
   profile - đổi lựa chọn là tiêu đề + trạng thái cập nhật theo, không lệch
   với những gì nút PLAY sẽ khởi chạy */
function selectedCombo(){return profiles.find(p=>p.loader===selectedLoader&&p.mc_version===selectedMc)}
function renderHomeProfiles(){
  const box=$('homeProfiles');
  if(!box)return;
  if(!profiles.length){
    box.innerHTML=`<div class="hprof-empty">${esc(t('home_pin_empty'))}</div>`;
    return;
  }
  const ordered=[...profiles].sort((a,b)=>{
    const aSel=a.loader===selectedLoader&&a.mc_version===selectedMc?1:0;
    const bSel=b.loader===selectedLoader&&b.mc_version===selectedMc?1:0;
    if(aSel!==bSel)return bSel-aSel;
    return cmpMcVerDesc(a.mc_version,b.mc_version);
  });
  box.innerHTML=ordered.slice(0,6).map(p=>{
    const sel=p.loader===selectedLoader&&p.mc_version===selectedMc;
    const ico=LOADER_ICON[p.loader]||LOADER_ICON.vanilla;
    return `<button type="button" class="hprof-chip${sel?' sel':''}" data-pl="${esc(p.loader)}" data-pm="${esc(p.mc_version)}">
      <img src="${ico}" alt="">
      <span class="hprof-chip-tx"><b>${esc(loaderLabel(p.loader))}</b><small>${esc(p.mc_version)}</small></span>
    </button>`;
  }).join('');
}

function renderHero(){
  const a=activeAccount();
  const combo=selectedCombo();
  $('heroTitle').textContent=selectedMc?`${loaderLabel(selectedLoader)} · ${selectedMc}`:t('hero_no_version');
  const qvl=$('qVerLabel');
  if(qvl)qvl.textContent=selectedMc||t('label_pick_ver');
  const qvi=$<HTMLImageElement>('qVerIco');
  if(qvi){
    qvi.src=LOADER_ICON[selectedLoader]||LOADER_ICON.vanilla;
    qvi.alt=loaderLabel(selectedLoader);
  }
  const qvm=$('qVerMeta');
  if(qvm){
    if(!selectedMc){
      qvm.innerHTML='';
    }else{
      const vRow=versions.find(v=>v.id===selectedMc);
      const latestRelId=versions.find(v=>v.type==='release')?.id;
      const pills:string[]=[];
      if(vRow?.releaseTime){
        pills.push(`<span class="q-ver-date">${esc(vRow.releaseTime.slice(0,10))}</span>`);
      }
      if(selectedMc===latestRelId){
        pills.push(`<span class="dd-badge latest">${esc(t('disc_sort_new'))}</span>`);
      }else if(vRow&&vRow.type!=='release'){
        pills.push(`<span class="dd-badge">${esc(vRow.type.replace('_',' '))}</span>`);
      }
      if(combo){
        pills.push(`<span class="q-ver-pill ok"><i aria-hidden="true"></i>${esc(t('state_installed'))}</span>`);
      }else{
        pills.push(`<span class="q-ver-pill">${esc(t('state_not_installed'))}</span>`);
      }
      qvm.innerHTML=pills.join('');
    }
  }
  const hIco=$<HTMLImageElement>('heroLoaderIco');
  if(hIco){
    hIco.src=LOADER_ICON[selectedLoader]||LOADER_ICON.vanilla;
    hIco.alt=loaderLabel(selectedLoader);
  }
  const st=$('heroState');
  const btn=$('btnPlay') as HTMLButtonElement;
  const fill=$('btnPlayFill');
  const hint=$('heroHint');
  if(installingTarget){
    if(st){st.classList.remove('run','off');st.classList.add('ok');$('heroStateLabel').textContent=`${installPct}%`}
    if(btn){btn.disabled=true;btn.classList.add('busy');btn.classList.remove('danger')}
    if(fill)fill.style.width=`${Math.max(5,installPct)}%`;
    $('btnPlayLabel').textContent=`${t('btn_installing')} · ${installPct}%`;
    if(hint){
      hint.classList.add('live');
      hint.textContent=installSub||`${loaderLabel(installingTarget.loader)} ${installingTarget.mc}`;
    }
  }else if(launchingBusy){
    if(st){st.classList.remove('ok','off');st.classList.add('run');$('heroStateLabel').textContent=t('btn_launching')}
    if(btn){btn.disabled=true;btn.classList.add('busy');btn.classList.remove('danger')}
    if(fill)fill.style.width='100%';
    $('btnPlayLabel').textContent=`${t('btn_launching')}…`;
    if(hint){hint.classList.add('live');hint.textContent=installSub||`${loaderLabel(selectedLoader)} ${selectedMc}`}
  }else{
    if(st){
      st.classList.remove('ok','run','off');
      if(running){st.classList.add('run');$('heroStateLabel').textContent=t('state_running')}
      else if(combo){st.classList.add('ok');$('heroStateLabel').textContent=t('state_installed')}
      else{st.classList.add('off');$('heroStateLabel').textContent=t('state_not_installed')}
    }
    if(hint){
      hint.classList.remove('live');
      hint.textContent=running?t('hint_running'):!selectedMc?t('hint_pick'):combo?(a?t('hint_ready'):t('hint_need_acc')):t('hint_install');
    }
    if(btn){btn.disabled=!selectedMc;btn.classList.remove('busy');btn.classList.toggle('danger',running)}
    if(fill)fill.style.width='0%';
    $('btnPlayLabel').textContent=running?t('btn_stop'):combo?t('btn_play'):t('btn_install');
  }
  renderHeroBuild();
  renderHomeProfiles();
  syncLibContextPill();
}

async function refreshProfiles(){
  try{
    const [p,s]=await Promise.all([invoke<Profile[]>('list_profiles'),invoke<Settings>('get_settings').catch(()=>settings)]);
    profiles=p;if(s)settings=s;
    renderAccount();renderQVers();renderVers();refreshHomeStats();
  }catch(e){toast(String(e),true)}
}
async function refreshAccounts(){
  try{
    const [a,s]=await Promise.all([invoke<Account[]>('list_accounts'),invoke<Settings>('get_settings').catch(()=>settings)]);
    accounts=a;if(s)settings=s;
    renderAccount();void renderAccList();refreshHomeStats();
  }catch(e){toast(String(e),true)}
}
async function refreshVersions(){try{versions=await invoke<VersionRow[]>('list_versions');renderVers();renderQVers();renderHero();refreshHomeStats();}catch(e){toast(String(e),true)}}

function renderQLoaders(){document.querySelectorAll<HTMLButtonElement>('#qLoaders .q-lbtn').forEach(b=>{const l=b.dataset.loader||'vanilla';const avail=loaderAvailable(l,selectedMc);b.classList.toggle('sel',l===selectedLoader);b.classList.toggle('na',!avail);b.disabled=!avail})}
function renderQVers(){
  /* Show all releases plus any non-release versions the user has installed (e.g. snapshots). */
  const installedIds=new Set(profiles.map(p=>p.mc_version));
  const list=versions.filter(v=>v.type==='release'||installedIds.has(v.id)||v.id===selectedMc);
  $('qVerCount').textContent=String(list.length);
  const el=$('qVerList');
  const selLico=hasLoaderIcon(selectedLoader)?LOADER_ICON[selectedLoader]:LOADER_ICON.vanilla;
  el.innerHTML=list.length?list.slice(0,120).map((v,i)=>{
    const sel=v.id===selectedMc;
    const inst=profiles.some(p=>p.loader===selectedLoader&&p.mc_version===v.id);
    const badges=[i===0&&v.type==='release'?`<span class="dd-badge latest">${esc(t('disc_sort_new'))}</span>`:'',
      v.type!=='release'?`<span class="dd-badge">${esc(v.type)}</span>`:'',
      inst?`<span class="dd-badge inst" title="${esc(tf('ver_chip_tip',{loader:loaderLabel(selectedLoader)}))}"><img src="${esc(selLico)}" alt="">${esc(t('state_installed'))}</span>`:'',
      sel?`<span class="dd-check">${icon('checkMini',13)}</span>`:''].join('');
    return `<button data-v="${esc(v.id)}" class="${sel?'sel':''}" aria-selected="${sel}"><span class="dd-ver">${esc(v.id)}</span><span class="dd-badges">${badges}</span></button>`;
  }).join(''):`<div class="q-vempty">${esc(t('ver_empty'))}</div>`;
}
function initSelection(){const p=activeProfile();selectedLoader=p?.loader||'vanilla';selectedMc=p?.mc_version||versions.find(v=>v.type==='release')?.id||'';$('qVerLabel').textContent=selectedMc||t('label_pick_ver');renderQLoaders();renderQVers();renderHero();}

async function activateInstalledSelection(){
  const combo=selectedCombo();
  if(!combo||!hasTauri){paintLib();return}
  if(settings?.active_profile===combo.id){paintLib();return}
  const prevDir=sysInfo.game_dir;
  if(settings)settings.active_profile=combo.id;
  try{
    await invoke('set_active_profile',{id:combo.id});
    await refreshSystemInfo();
    if(sysInfo.game_dir!==prevDir){
      libEpoch++;
      void loadMcOptions();
      LIB_TYPES.forEach(t=>{libFiles[t]=undefined;libMeta[t]=undefined;libMissing[t]=undefined;void refreshLib(t,true)});
    }else{
      paintLib();
    }
  }catch{/* keep UI responsive */}
}

document.querySelectorAll<HTMLButtonElement>('#qLoaders .q-lbtn').forEach(b=>b.addEventListener('click',()=>{selectedLoader=b.dataset.loader||'vanilla';renderQLoaders();renderQVers();renderHero();void activateInstalledSelection();}));
const qVerDd=document.querySelector<HTMLElement>('.q-ver-dd');
function closeVerMenu(){qVerDd?.classList.remove('open');$('qVerMenu').classList.remove('open');}
$('qVerBtn')?.addEventListener('click',e=>{e.stopPropagation();closeBuildMenu();const open=!$('qVerMenu').classList.contains('open');qVerDd?.classList.toggle('open',open);$('qVerMenu').classList.toggle('open',open)});
$('qVerList')?.addEventListener('click',e=>{const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-v]');if(!b)return;selectedMc=b.dataset.v||'';$('qVerLabel').textContent=selectedMc;closeVerMenu();renderQVers();renderHero();void activateInstalledSelection();});
const qBuildDd=document.querySelector<HTMLElement>('.q-build-dd');
function closeBuildMenu(){qBuildDd?.classList.remove('open');$('qBuildMenu')?.classList.remove('open');}
$('qBuildBtn')?.addEventListener('click',e=>{e.stopPropagation();closeVerMenu();const open=!$('qBuildMenu')?.classList.contains('open');qBuildDd?.classList.toggle('open',open);$('qBuildMenu')?.classList.toggle('open',open)});
$('qBuildList')?.addEventListener('click',e=>{const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-build]');if(!b)return;pickBuild(b.dataset.build||'')});
document.addEventListener('click',e=>{if(!qVerDd?.contains(e.target as Node))closeVerMenu();if(!qBuildDd?.contains(e.target as Node))closeBuildMenu()});
document.addEventListener('keydown',e=>{if(e.key==='Escape'){closeVerMenu();closeBuildMenu()}});

function matchesVerType(kind:string,installed=false):boolean{
  if(verTypeFilter==='installed')return installed;
  if(verTypeFilter==='release')return kind==='release';
  if(verTypeFilter==='snapshot')return kind==='snapshot';
  return kind==='old_beta'||kind==='old_alpha';
}
function renderVers(){$('vInstCount').textContent=String(versions.filter(v=>v.installed).length);if(!$('page-versions')?.classList.contains('active'))return;const q=(($('verSearch') as HTMLInputElement)?.value||'').trim().toLowerCase();const list=versions.filter(v=>matchesVerType(v.type,v.installed)&&(!q||v.id.toLowerCase().includes(q)));$('verList').innerHTML=list.length?list.slice(0,250).map(v=>{const loaders=installedLoaders(v.id).filter(hasLoaderIcon);const chips=loaders.map(l=>`<span class="v-loader" title="${esc(tf('ver_chip_tip',{loader:loaderLabel(l)}))}"><img src="${esc(LOADER_ICON[l])}" alt="">${esc(loaderLabel(l))}</span>`).join('');const busyHere=installingTarget?.mc===v.id;const isInst=v.installed||loaders.length>0;const uninstBtn=isInst&&!busyHere?`<button class="vbtn danger-ghost" data-uninstall="${esc(v.id)}" title="${esc(t('btn_uninstall'))} ${esc(v.id)}">${icon('trash',13)}<span>${esc(t('btn_uninstall'))}</span></button>`:'';return `<div class="vrow"><span class="vname">${esc(v.id)}</span><span class="vtag ${esc(v.type)}">${esc(v.type.replace('_',' '))}</span><span class="vmeta">${esc(v.releaseTime.slice(0,10))}</span><span class="vright">${chips}${isInst&&!loaders.length&&!busyHere?`<span class="vok">${icon('checkMini',12)} ${esc(t('state_installed'))}</span>`:''}${uninstBtn}<button class="vbtn" data-install="${esc(v.id)}" ${busyHere?'disabled':''}>${busyHere?`${t('btn_installing')} ${installPct}%`:isInst?t('btn_manage'):t('disc_install')}</button></span></div>`}).join(''):`<div class="q-vempty">${esc(t('ver_empty'))}</div>`}
$('verSearch')?.addEventListener('input',renderVers);
$('verTypePills')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-vtype]');
  if(!b)return;
  verTypeFilter=(b.dataset.vtype as 'release'|'installed'|'snapshot'|'old')||'release';
  document.querySelectorAll<HTMLButtonElement>('#verTypePills button').forEach(x=>x.classList.toggle('on',x===b));
  renderVers();
});

let uninstTargetMc='';
function closeUninstallModal(){$('uninstallOverlay')?.classList.remove('open');uninstTargetMc=''}
function openUninstallPicker(mc:string){
  if(!mc||installingTarget||launchingBusy)return;
  uninstTargetMc=mc;
  $('platOverlay')?.classList.remove('open');
  const profs=profiles.filter(p=>p.mc_version===mc);
  const multi=profs.length>=2;
  setText('uninstTitle',`${t('btn_uninstall')} Minecraft ${mc}`);
  setText('uninstSub',multi?t('uninst_sub_multi'):t('uninst_sub_single'));
  const listEl=$('uninstList');
  if(listEl){
    if(profs.length){
      listEl.innerHTML=profs.map(p=>{
        const lico=LOADER_ICON[p.loader]||LOADER_ICON.vanilla;
        return `<div class="uninst-row">
          <img src="${esc(lico)}" alt="">
          <div class="uninst-row-tx">
            <b>${esc(loaderLabel(p.loader))} ${esc(mc)}</b>
            <small>${esc(p.version_id)}</small>
          </div>
          ${multi?`<button type="button" class="vbtn danger-ghost" data-uninst-prof="${esc(p.id)}">${icon('trash',12)}<span>${esc(t('btn_uninstall'))}</span></button>`:''}
        </div>`;
      }).join('');
    }else{
      listEl.innerHTML=`<div class="uninst-row"><img src="${esc(LOADER_ICON.vanilla)}" alt=""><div class="uninst-row-tx"><b>Minecraft ${esc(mc)}</b><small>versions/${esc(mc)}</small></div></div>`;
    }
  }
  const allBtn=$<HTMLButtonElement>('uninstAllBtn');
  if(allBtn){
    allBtn.textContent=multi?`${t('btn_uninstall_all')} (${profs.length})`:t('btn_uninstall');
  }
  $('uninstallOverlay')?.classList.add('open');
}

$('uninstClose')?.addEventListener('click',closeUninstallModal);
$('uninstCancel')?.addEventListener('click',closeUninstallModal);
$('uninstallOverlay')?.addEventListener('click',e=>{if(e.target===$('uninstallOverlay'))closeUninstallModal()});
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&$('uninstallOverlay')?.classList.contains('open'))closeUninstallModal()});

$('uninstList')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-uninst-prof]');
  if(!b)return;
  const pid=b.dataset.uninstProf||'';
  const mc=uninstTargetMc;
  if(!pid||!mc)return;
  b.disabled=true;
  void invoke<{removed:string;name:string;freed_bytes:number}>('delete_profile',{id:pid,deleteFiles:true}).then(async res=>{
    await syncAfterInstall();
    const mb=res.freed_bytes?` (~${Math.max(1,Math.round(res.freed_bytes/1048576))} MB)`:'';
    toast(`${t('btn_uninstall')}: ${res.name}${mb}`);
    const rem=profiles.filter(p=>p.mc_version===mc);
    if(rem.length>0)openUninstallPicker(mc);
    else closeUninstallModal();
  }).catch(err=>{b.disabled=false;toast(String(err),true)});
});

$('uninstAllBtn')?.addEventListener('click',()=>{
  const mc=uninstTargetMc;
  if(!mc||installingTarget||launchingBusy)return;
  const btn=$<HTMLButtonElement>('uninstAllBtn');
  if(btn)btn.disabled=true;
  void invoke<{mc:string;removed_profiles:number;freed_bytes:number}>('uninstall_version',{mc}).then(async res=>{
    closeUninstallModal();
    await syncAfterInstall();
    const mb=Math.max(1,Math.round((res.freed_bytes||0)/1048576));
    toast(`${t('btn_uninstall')} ${mc} (~${mb} MB)`);
  }).catch(err=>toast(String(err),true)).finally(()=>{if(btn)btn.disabled=false});
});

$('verList')?.addEventListener('click',e=>{
  const un=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-uninstall]');
  if(un){openUninstallPicker(un.dataset.uninstall||'');return}
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-install]');
  if(!b)return;
  openPlatformPicker(b.dataset.install||'');
});

const LOADER_ICON:Record<string,string>={vanilla:'/loaders/vanilla.png',fabric:'/loaders/fabric.png',quilt:'/loaders/quilt.png',forge:'/loaders/forge-mark.svg',neoforge:'/loaders/neoforge.ico'};
const hasLoaderIcon=(l:string)=>Object.prototype.hasOwnProperty.call(LOADER_ICON,l);
/* platforms (loaders) already installed for a version - from profiles */
function installedLoaders(mc:string):string[]{return [...new Set(profiles.filter(p=>p.mc_version===mc).map(p=>p.loader))]}
/** Which loaders exist for a Minecraft version. Forge installers start at 1.6, Fabric/Quilt need 1.14+, NeoForge 1.20.1+.
 *  Snapshots and anything not shaped "1.x[.y]" are treated as modern (all loaders available). */
function loaderAvailable(loader:string,mc:string):boolean{
  if(loader==='vanilla')return true;
  const m=/^1\.(\d+)(?:\.(\d+))?$/.exec(mc);
  if(!m)return true; // snapshot / unusual id: don't block
  const major=Number(m[1]),minor=Number(m[2]||0);
  if(loader==='forge')return major>=6;
  if(loader==='fabric'||loader==='quilt')return major>=14;
  if(loader==='neoforge')return major>20||(major===20&&minor>=1);
  return true;
}
/** The build installed for this loader + game version, parsed back out of the profile version id. */
function installedBuild(loader:string,mc:string){
  const p=profiles.find(x=>x.loader===loader&&x.mc_version===mc);
  if(!p)return '';
  const id=p.version_id;
  if(loader==='fabric'||loader==='quilt')return id.replace(`${loader}-loader-`,'').replace(`-${mc}`,'');
  if(loader==='forge')return /forge-?(\d[\d.]*)/i.exec(id)?.[1]?.replace(/\.$/,'')||'';
  if(loader==='neoforge')return id.replace(/^neoforge-/,'');
  return '';
}
/** Hides abandoned series once a stable build exists, keeping the list to what players actually pick. */
function offeredBuilds(list:LoaderBuild[],keep:string[]=[]):LoaderBuild[]{
  if(!list.some(b=>b.stable))return list;
  return list.filter(b=>b.stable||keep.includes(b.version));
}
function buildKey(){return `${selectedLoader}|${selectedMc}`}
function heroBuilds():LoaderBuild[]|null{const c=buildCache.get(buildKey());return Array.isArray(c)?c:null}
async function loadHeroBuilds(){
  const key=buildKey(),[loader,mc]=key.split('|');
  if(buildCache.has(key)||!hasTauri)return;
  buildCache.set(key,'loading');
  try{buildCache.set(key,await invoke<LoaderBuild[]>('list_loader_versions',{mc,loader}))}
  catch{buildCache.set(key,'error')}
  if(buildKey()===key)renderHeroBuild();
}
/** The build Play will install: what's installed, else the player's pick, else the newest stable build. */
function heroBuild():string{
  const have=installedBuild(selectedLoader,selectedMc);if(have)return have;
  const list=heroBuilds()||[];
  if(pickedBuild&&list.some(b=>b.version===pickedBuild))return pickedBuild;
  return (list.find(b=>b.recommended)||list.find(b=>b.stable)||list[0])?.version||'';
}
function renderHeroBuild(){
  const field=$('qBuildField');if(!field)return;
  const show=!!selectedMc&&selectedLoader!=='vanilla'&&loaderAvailable(selectedLoader,selectedMc);
  field.hidden=!show;
  field.closest('.hero-fields')?.classList.toggle('three',show);
  if(!show)return;
  if(pickedFor!==buildKey()){pickedFor=buildKey();pickedBuild=''}
  void loadHeroBuilds();
  const state=buildCache.get(buildKey());
  const list=heroBuilds()||[];
  const have=installedBuild(selectedLoader,selectedMc);
  const cur=heroBuild();
  const ico=$<HTMLImageElement>('qBuildIco');
  if(ico){ico.src=LOADER_ICON[selectedLoader]||LOADER_ICON.vanilla;ico.alt=loaderLabel(selectedLoader);}
  setText('qBuildHead',loaderLabel(selectedLoader));
  setText('qBuildLabel',state==='loading'?'…':state==='error'?t('label_unavailable'):cur||t('lv_none'));
  const curB=list.find(b=>b.version===cur);
  const meta=$('qBuildMeta');
  if(meta)meta.innerHTML=have?`<span class="dd-badge inst">${esc(t('state_installed'))}</span>`
    :curB?.recommended?`<span class="dd-badge rec">${esc(t('lv_recommended'))}</span>`
    :curB&&!curB.stable?`<span class="dd-badge">${esc(t('lv_beta'))}</span>`:'';
  const shown=offeredBuilds(list,[cur,have]);
  const box=$('qBuildList');
  if(!box)return;
  box.innerHTML=state==='loading'?`<div class="q-vempty"><span class="spinner"></span></div>`
    :state==='error'?`<div class="q-vempty">${esc(t('label_unavailable'))}</div>`
    :shown.length?shown.slice(0,150).map(b=>{
      const sel=b.version===cur;
      // At most two tags so the row never overflows: kind, then installed, then the check.
      const kind=b.recommended?`<span class="dd-badge rec">${esc(t('lv_recommended'))}</span>`
        :b.latest?`<span class="dd-badge latest">${esc(t('disc_sort_new'))}</span>`
        :!b.stable?`<span class="dd-badge">${esc(t('lv_beta'))}</span>`:'';
      const tags=[kind,
        b.version===have?`<span class="dd-badge inst">${esc(t('state_installed'))}</span>`:'',
        sel?`<span class="dd-check">${icon('checkMini',13)}</span>`:''].join('');
      return `<button data-build="${esc(b.version)}" class="${sel?'sel':''}" aria-selected="${sel}"><span class="dd-ver">${esc(b.version)}</span><span class="dd-badges">${tags}</span></button>`;
    }).join(''):`<div class="q-vempty">${esc(t('lv_none'))}</div>`;
}
function pickBuild(v:string){
  closeBuildMenu();
  const have=installedBuild(selectedLoader,selectedMc);
  if(have){
    // Installed already: picking another build swaps the installed one.
    if(v!==have&&!installingTarget&&!launchingBusy)void install(selectedLoader,selectedMc,v);
    return;
  }
  pickedBuild=v;renderHeroBuild();
}
function openPlatformPicker(mc:string){$('platTitle').textContent=tf('plat_install_title',{mc});$('platSub').textContent=t('plat_choose_sub');$('platOverlay').dataset.mc=mc;const opts=['vanilla','fabric','quilt','forge','neoforge'];const byLoader=new Map(profiles.filter(p=>p.mc_version===mc).map(p=>[p.loader,p]));$('platGrid').innerHTML=opts.map(l=>{const prof=byLoader.get(l);const has=!!prof;const lName=esc(loaderLabel(l));const avail=has||loaderAvailable(l,mc);return `<button class="plat-btn${has?' inst':''}${avail?'':' plat-na'}" data-loader="${esc(l)}"${avail?'':' disabled'} title="${has?esc(tf('plat_installed_tip',{loader:loaderLabel(l),mc})):avail?esc(t('label_available')):esc(tf('plat_unavailable',{loader:loaderLabel(l),mc}))}">${has?`<span class="plat-rm" data-rm-profile="${esc(prof!.id)}" title="${esc(tf('plat_remove_tip',{loader:loaderLabel(l),mc}))}">×</span>`:''}<span class="plat-ico"><img src="${esc(LOADER_ICON[l]||LOADER_ICON.vanilla)}" alt=""></span><span class="plat-name">${lName}</span><span class="plat-tag">${esc(has?t('state_installed'):avail?t('label_available'):t('label_unavailable'))}</span></button>`}).join('');const vRow=versions.find(v=>v.id===mc);const unBtn=$('platUninstallAll');if(unBtn)unBtn.hidden=!(vRow?.installed||byLoader.size>0);$('platOverlay').classList.add('open')}
$('platUninstallAll')?.addEventListener('click',()=>{const mc=$('platOverlay').dataset.mc||'';if(mc)openUninstallPicker(mc)});
$('platCancel')?.addEventListener('click',()=>$('platOverlay').classList.remove('open'));
$('platClose')?.addEventListener('click',()=>$('platOverlay').classList.remove('open'));
$('platOverlay')?.addEventListener('click',e=>{if(e.target===$('platOverlay'))$('platOverlay').classList.remove('open')});
$('platGrid')?.addEventListener('click',e=>{
  const rm=(e.target as HTMLElement).closest<HTMLElement>('[data-rm-profile]');
  if(rm){
    e.stopPropagation();
    const pid=rm.dataset.rmProfile||'';
    const mc=$('platOverlay').dataset.mc||'';
    void showConfirm(t('plat_remove_title'),tf('plat_remove_msg',{name:pid}),t('btn_remove'),true).then(async ok=>{
      if(!ok)return;
      try{
        await invoke('delete_profile',{id:pid,deleteFiles:true});
        await Promise.all([refreshProfiles(),refreshVersions()]);
        toast(tf('plat_removed',{name:pid}));
        openPlatformPicker(mc);
      }catch(err){toast(String(err),true)}
    });
    return;
  }
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-loader]');if(!b||b.disabled)return;const mc=$('platOverlay').dataset.mc||'';const loader=b.dataset.loader||'vanilla';$('platOverlay').classList.remove('open');if(loader==='vanilla')void install(loader,mc);else void openLoaderVersions(loader,mc);
});

function renderLoaderVersions(){
  const box=$('lvList');if(!box||!lvState)return;
  const have=installedBuild(lvState.loader,lvState.mc);
  const shown=offeredBuilds(lvState.builds,[have,lvState.pick]);
  if(!lvState.builds.length){box.innerHTML=`<div class="lv-empty"><span class="spinner"></span></div>`;return}
  box.innerHTML=shown.map(b=>`<button type="button" class="lv-row${b.version===lvState!.pick?' on':''}" data-lv="${esc(b.version)}"><i></i><span class="lv-v">${esc(b.version)}</span>${b.latest?`<span class="lv-tag new">${esc(t('disc_sort_new'))}</span>`:''}${b.recommended?`<span class="lv-tag rec">${esc(t('lv_recommended'))}</span>`:''}${!b.stable?`<span class="lv-tag beta">${esc(t('lv_beta'))}</span>`:''}${b.version===have?`<span class="lv-tag inst">${esc(t('state_installed'))}</span>`:''}</button>`).join('')||`<div class="lv-empty">${esc(t('lv_none'))}</div>`;
  const btn=$<HTMLButtonElement>('lvInstall');
  if(btn){btn.disabled=!lvState.pick||lvState.pick===have;btn.textContent=have&&lvState.pick!==have?t('lv_switch'):t('disc_install')}
}
async function openLoaderVersions(loader:string,mc:string){
  lvState={loader,mc,builds:[],pick:''};
  const ico=$<HTMLImageElement>('lvIco');if(ico)ico.src=LOADER_ICON[loader]||LOADER_ICON.vanilla;
  setText('lvEyebrow',loaderLabel(loader));
  setText('lvTitle',tf('lv_title',{loader:loaderLabel(loader),mc}));
  renderLoaderVersions();
  $('lvOverlay').classList.add('open');
  try{
    const builds=await invoke<LoaderBuild[]>('list_loader_versions',{mc,loader});
    if(!lvState||lvState.loader!==loader||lvState.mc!==mc)return;
    lvState.builds=builds;
    const have=installedBuild(loader,mc);
    lvState.pick=have||(builds.find(b=>b.recommended)||builds.find(b=>b.stable)||builds[0])?.version||'';
    renderLoaderVersions();
  }catch(e){
    $('lvOverlay').classList.remove('open');
    toast(String(e),true);
  }
}
$('lvList')?.addEventListener('click',e=>{const b=(e.target as HTMLElement).closest<HTMLElement>('[data-lv]');if(!b||!lvState)return;lvState.pick=b.dataset.lv||'';renderLoaderVersions()});
for(const id of ['lvCancel','lvClose'])$(id)?.addEventListener('click',()=>{$('lvOverlay').classList.remove('open');lvState=null});
$('lvOverlay')?.addEventListener('click',e=>{if(e.target===$('lvOverlay')){$('lvOverlay').classList.remove('open');lvState=null}});
$('lvInstall')?.addEventListener('click',()=>{
  if(!lvState?.pick)return;
  const {loader,mc,pick}=lvState;
  $('lvOverlay').classList.remove('open');lvState=null;
  void install(loader,mc,pick);
});

let installOverlayDismissed = false;
let lastInstallArgs: { loader: string; mc: string } | null = null;

function setInstallStep(stage: string){
  const order = ['prep','java','game','assets','loader'];
  const mapStage: Record<string, string> = {
    manifest: 'prep',
    java: 'java',
    client: 'game',
    natives: 'game',
    libraries: 'assets',
    assets: 'assets',
    loader: 'loader',
  };
  const cur = mapStage[stage] || 'prep';
  const curIdx = order.indexOf(cur);
  document.querySelectorAll<HTMLElement>('#instSteps .inst-step').forEach(el=>{
    const idx = order.indexOf(el.dataset.istep || 'prep');
    el.classList.toggle('done', idx >= 0 && idx < curIdx);
    el.classList.toggle('active', idx === curIdx);
  });
}

function openInstallOverlay(loader: string, mc: string){
  installOverlayDismissed = false;
  lastInstallArgs = { loader, mc };
  const loaderName = loaderLabel(loader);
  const ico = $<HTMLImageElement>('instLoaderIco');
  if(ico){
    ico.src = LOADER_ICON[loader] || LOADER_ICON.vanilla;
    ico.alt = loaderName;
  }
  setText('instComboPill', `${loaderName} · ${mc}`);
  setText('instTitle', `${loaderName} ${mc}`);
  setText('instStageText', `${t('btn_installing')}…`);
  setText('instPct', '2%');
  setText('instMetrics', '-');
  const fill = $('instFill');
  if(fill) fill.style.width = '2%';
  $('instDot')?.classList.remove('err');
  const errActs = $('instErrActs');
  if(errActs) errActs.hidden = true;
  setInstallStep('manifest');
  $('installOverlay')?.classList.add('open');
}

function closeInstallOverlay(){
  $('installOverlay')?.classList.remove('open');
}

$('instHideBtn')?.addEventListener('click',()=>{
  installOverlayDismissed = true;
  closeInstallOverlay();
});
$('instErrClose')?.addEventListener('click',()=>closeInstallOverlay());
$('instRetry')?.addEventListener('click',()=>{
  if(!lastInstallArgs) return;
  const { loader, mc } = lastInstallArgs;
  closeInstallOverlay();
  void install(loader, mc);
});

async function install(loader:string,mc:string,version?:string){
  if(installingTarget||launchingBusy)return;
  const loaderName=loaderLabel(loader);
  selectedLoader=loader;selectedMc=mc;
  if(version){pickedBuild=version;pickedFor=buildKey();}
  installingTarget={loader,mc};
  installPct=2;
  installSub=`${loaderName} ${mc}`;
  $('qVerLabel').textContent=selectedMc;
  renderQLoaders();renderQVers();renderHero();renderVers();
  openInstallOverlay(loader, mc);
  $('statusText').textContent=`${t('btn_installing')} ${loaderName} ${mc}…`;
  setBar(true);
  try{
    if(loader==='vanilla')await invoke('install_version',{id:mc});
    else await invoke('install_loader',{mc,loader,version:version||null});
  }catch(e){
    resetBar();
    $('instDot')?.classList.add('err');
    setText('instStageText', t('inst_err_title'));
    setText('instMetrics', String(e));
    const errActs = $('instErrActs');
    if(errActs) errActs.hidden = false;
    toast(String(e),true);
  }
}

$('btnPlay')?.addEventListener('click',()=>{if(installingTarget||launchingBusy)return;if(running){void invoke('stop_game').catch(e=>toast(String(e),true));return}if(!selectedMc){toast(t('toast_pick_ver'),true);return}const combo=selectedCombo();if(!combo){if(selectedLoader==='vanilla')void install(selectedLoader,selectedMc);else if(!loaderAvailable(selectedLoader,selectedMc))toast(tf('plat_unavailable',{loader:loaderLabel(selectedLoader),mc:selectedMc}),true);else void install(selectedLoader,selectedMc,heroBuild()||undefined);return}if(!activeAccount()){goPage('account');toast(t('hint_need_acc'),true);return}if(settings)settings.active_profile=combo.id;void invoke('set_active_profile',{id:combo.id}).then(async()=>{try{launchingBusy=true;installSub=`${loaderLabel(combo.loader)} ${combo.mc_version}`;renderHero();$('statusText').textContent=t('status_starting');setBar(true);await invoke('launch_active')}catch(e){resetBar();toast(String(e),true)}}).catch(e=>toast(String(e),true))});

let accFilter:'all'|'msa'|'offline'='all';
const MS_BADGE_SVG=`<svg width="11" height="11" viewBox="0 0 21 21" fill="none" aria-hidden="true"><rect x="1" y="1" width="9" height="9" fill="#f25022"/><rect x="11" y="1" width="9" height="9" fill="#7fba00"/><rect x="1" y="11" width="9" height="9" fill="#00a4ef"/><rect x="11" y="11" width="9" height="9" fill="#ffb900"/></svg>`;
async function renderAccList(){
  const el=$('accList');
  if($('accSavedCount'))$('accSavedCount').textContent=String(accounts.length);
  const shown=accFilter==='all'?accounts:accounts.filter(a=>a.kind===accFilter);
  if(!shown.length){el.innerHTML=`<div class="acc-empty">${esc(t('acc_empty'))}</div>`;return}
  const heads=await Promise.all(shown.map(a=>accountHead(a)));
  el.innerHTML=shown.map((a,i)=>`<div class="acc-card ${a.active?'sel':''}" data-aid="${esc(a.id)}">
    <div class="acc-card-top">
      <span class="ava${heads[i]?' skin':''}">${heads[i]?`<img src="${heads[i]}" alt="">`:esc(a.name[0]?.toUpperCase()||'?')}</span>
      <span class="acc-main">
        <b>${esc(a.name)}</b>
        <span class="kind">${a.kind==='msa'?MS_BADGE_SVG:''}<span>${esc(accountKindLabel(a))}</span></span>
      </span>
      <button type="button" class="acc-del" data-del="${esc(a.id)}" title="${esc(t('acc_del_title'))}">×</button>
    </div>
    <div class="acc-card-foot">
      <span class="acc-uuid">${esc(a.uuid.slice(0,18))}</span>
      <span class="acc-card-state">${esc(a.active?t('ward_equipped'):t('nav_account'))}</span>
    </div>
  </div>`).join('');
}
document.querySelectorAll<HTMLButtonElement>('.acc-filter[data-acc-filter]').forEach(btn=>{
  btn.addEventListener('click',()=>{
    accFilter=(btn.dataset.accFilter as 'all'|'msa'|'offline')||'all';
    document.querySelectorAll<HTMLButtonElement>('.acc-filter[data-acc-filter]').forEach(b=>b.classList.toggle('is-active',b===btn));
    void renderAccList();
  });
});
$('accFocusLocalBtn')?.addEventListener('click',()=>{
  const inp=$<HTMLInputElement>('offlineName');
  inp?.scrollIntoView({behavior:'smooth',block:'center'});
  setTimeout(()=>inp?.focus(),180);
});
$('msLoginBtn2')?.addEventListener('click',()=>$('msLoginBtn')?.click());
$('accList')?.addEventListener('click',e=>{const del=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-del]');if(del){void showConfirm(t('acc_del_title'),t('acc_del_msg'),t('confirm_delete'),true).then(ok=>{if(ok)void invoke('delete_account',{id:del.dataset.del||''}).then(refreshAccounts).catch(e=>toast(String(e),true))});return}const row=(e.target as HTMLElement).closest<HTMLElement>('div[data-aid]');if(row)void invoke('set_active_account',{id:row.dataset.aid}).then(refreshAccounts).catch(e=>toast(String(e),true))});
$('offlineGo')?.addEventListener('click',()=>{const n=(($('offlineName') as HTMLInputElement).value||'').trim();if(!n){toast(t('acc_name_req'),true);return}if(!/^[A-Za-z0-9_]{1,16}$/.test(n)){toast(t('acc_name_invalid'),true);return}void invoke('login_offline',{name:n}).then(()=>{($('offlineName') as HTMLInputElement).value='';void refreshAccounts();toast(tf('acc_added',{name:n}))}).catch(e=>toast(String(e),true))});
$('offlineName')?.addEventListener('keydown',e=>{if((e as KeyboardEvent).key==='Enter')$('offlineGo')?.click()});
let msLoginBusy=false;
let msVerifyUrl='https://www.microsoft.com/link';
function setMsCodeBoxOpen(open:boolean){
  const box=$('msCodeBox');if(box)box.hidden=!open;
  const btn=$<HTMLButtonElement>('msLoginBtn');if(btn)btn.disabled=open||msLoginBusy;
  const btn2=$<HTMLButtonElement>('msLoginBtn2');if(btn2)btn2.disabled=open||msLoginBusy;
}
$('msCopyCode')?.addEventListener('click',()=>{
  const code=($('msUserCode')?.textContent||'').trim();
  if(code)void navigator.clipboard?.writeText(code).then(()=>toast(t('acc_ms_copied'))).catch(()=>{});
});
$('msOpenLink')?.addEventListener('click',()=>{
  if(hasTauri)void invoke('open_url',{url:msVerifyUrl}).catch(e=>toast(String(e),true));
});
$('msCancelBtn')?.addEventListener('click',()=>{
  if(hasTauri)void invoke('cancel_ms_login').catch(()=>{});
  msLoginBusy=false;
  setMsCodeBoxOpen(false);
});
$('msLoginBtn')?.addEventListener('click',async()=>{
  if(!hasTauri){toast(t('upd_desktop_only'),true);return}
  if(msLoginBusy)return;
  msLoginBusy=true;
  const btn=$<HTMLButtonElement>('msLoginBtn');if(btn)btn.disabled=true;
  try{
    const prompt=await invoke<{user_code:string;device_code:string;verification_uri:string;expires_in:number;interval:number}>('begin_ms_login');
    msVerifyUrl=prompt.verification_uri||'https://www.microsoft.com/link';
    setText('msUserCode',prompt.user_code);
    setText('msCodeStatus',t('acc_ms_waiting'));
    setMsCodeBoxOpen(true);
    void navigator.clipboard?.writeText(prompt.user_code).catch(()=>{});
    void invoke('open_url',{url:msVerifyUrl}).catch(()=>{});
    const acc=await invoke<Account>('poll_ms_login',{deviceCode:prompt.device_code,interval:prompt.interval,expiresIn:prompt.expires_in});
    await refreshAccounts();
    toast(tf('acc_added',{name:acc.name}));
  }catch(e){
    const msg=String(e);
    if(!msg.toLowerCase().includes('cancelled'))toast(msg,true);
  }finally{
    msLoginBusy=false;
    setMsCodeBoxOpen(false);
  }
});
function triggerSkinReset(){
  const a=activeAccount();
  if(!a)return;
  void invoke<boolean>('remove_skin',{name:a.name}).then(async ok=>{
    headCache.delete(a.id);
    await paintHeads();
    void renderAccList();
    if(ok)toast(tf('ward_skin_reset',{name:a.name}));
  }).catch(err=>toast(String(err),true));
}
$('accSkinReset')?.addEventListener('click',triggerSkinReset);
$('accOpenWardrobe')?.addEventListener('click',()=>goPage('wardrobe'));
$('homeManageVers')?.addEventListener('click',()=>goPage('versions'));
$('homeAllServers')?.addEventListener('click',()=>goPage('servers'));
$('homeSrvAdd')?.addEventListener('click',()=>openSrvModal());
$('homeProfiles')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-pl]');
  if(!b)return;
  selectedLoader=b.dataset.pl||'vanilla';
  selectedMc=b.dataset.pm||'';
  $('qVerLabel').textContent=selectedMc||t('label_pick_ver');
  renderQLoaders();
  renderQVers();
  renderHero();
  void activateInstalledSelection();
});

/* Global UX shortcuts: Escape closes topmost modal; Ctrl/Cmd+K or Ctrl/Cmd+F focuses active search bar. */
document.addEventListener('keydown',e=>{
  if((e.ctrlKey||e.metaKey)&&(e.key.toLowerCase()==='k'||e.key.toLowerCase()==='f')){
    const active=document.querySelector<HTMLElement>('.page.active');
    const candidates=active?.querySelectorAll<HTMLInputElement>('.search input, .clean-search input, .log-search input');
    const search=candidates?Array.from(candidates).find(el=>el.offsetParent!==null):undefined;
    if(search){e.preventDefault();search.focus();search.select()}
    return;
  }
  if(e.key==='Escape'){
    if($('confirmOverlay')?.classList.contains('open'))return;
    if($('catalogDetailOverlay')?.classList.contains('open')){closeCatalogDetail();return}
    if($('srvDetailOverlay')?.classList.contains('open')){closeSrvDetail();return}
    if($('platOverlay')?.classList.contains('open')){$('platOverlay').classList.remove('open');return}
  }
});

function setText(id:string,v:string){const el=$(id);if(el)el.textContent=v}

interface LibFile{name:string;size:number;modified:number;enabled:boolean}
interface LibMeta{title:string;icon_url:string;version:string;mc_version?:string;authors:string[];description:string;mod_id:string;loader:string;depends:string[]}
const LIB_TYPES=['mod','resourcepack','shaderpack'] as const;
type LibType=typeof LIB_TYPES[number];
const LIB_TAB:Record<LibType,string>={mod:'mods',resourcepack:'rp',shaderpack:'shaders'};
const LIB_COUNT:Record<LibType,string>={mod:'tabCountMods',resourcepack:'tabCountRp',shaderpack:'tabCountShaders'};
const LIB_DIR:Record<LibType,string>={mod:'mods',resourcepack:'resourcepacks',shaderpack:'shaderpacks'};
const QC:Record<string,string>={mod:'qcCountMods',resourcepack:'qcCountRp',shaderpack:'qcCountSh'};

const libFiles:Record<string,LibFile[]|undefined>={};
const libMeta:Record<string,Record<string,LibMeta>|undefined>={};
const libMissing:Record<string,Record<string,string[]>|undefined>={};
const LIB_AUTO_MS=4000;
let libAutoTimer:number|undefined;
let libEpoch=0;
let libType:LibType='mod';
let libQuery='';
let libSortMode='name';
let libFilter='all';
let libLoader='all';

const stripped=(n:string)=>n.replace(/\.disabled$/i,'');
const fmtSize=(n:number)=>n<1048576?Math.round(n/1024)+' KB':(n/1048576).toFixed(1)+' MB';
const LOADER_LABEL:Record<string,string>={fabric:'Fabric',quilt:'Quilt',forge:'Forge',neoforge:'NeoForge',pack:'Pack',shader:'Shader','':'Unknown'};

function metaOf(t:LibType,f:LibFile):LibMeta|undefined{
  const m=libMeta[t]||{};
  return m[f.name]||m[stripped(f.name)];
}
function titleOf(t:LibType,f:LibFile):string{
  const m=metaOf(t,f);
  return (m?.title||'').trim()||stripped(f.name).replace(/\.(jar|zip)$/i,'');
}
function missingOf(t:LibType,f:LibFile):string[]{
  const m=libMissing[t]||{};
  return m[f.name]||m[stripped(f.name)]||[];
}

function libEmpty(title:string,hint:string){
  const targetDisc=libType;
  $('libGrid').innerHTML=`<div class="lib2-empty">${icon('cube',40)}<b>${esc(title)}</b><span>${esc(hint)}</span><button type="button" class="btn-primary btn-sm" data-open-disc="${esc(targetDisc)}">${icon('compass',14)}<span>${esc(t('nav_discover'))}</span></button></div>`;
}
function libSkeleton(){
  $('libGrid').innerHTML=Array.from({length:8},()=>'<div class="lib2-skel"><span></span><div class="lib2-skel-tx"><i></i><i class="sm"></i></div></div>').join('');
}

function cleanMcVer(m?:LibMeta,fileName?:string):string{
  const raw=(m?.mc_version||'').trim();
  if(raw&&raw!=='-')return raw;
  if(!fileName)return '';
  const low=stripped(fileName).replace(/\.(jar|zip)$/i,'').toLowerCase();
  const explicit=low.match(/(?:mc[-_]?|minecraft[-_]?|for[-_]mc[-_]?)?(1\.\d{1,2}(?:\.\d{1,2}|\.x)?)(?![0-9a-z])/);
  if(explicit){
    const tok=explicit[1];
    const minor=Number(tok.split('.')[1]||0);
    if(low.includes(`mc${tok}`)||low.includes(`mc-${tok}`)||low.includes(`+${tok}`)||tok==='1.7.10'||tok==='1.8.9'||minor>=9)return tok;
  }
  return '';
}

function parseMcTuple(v:string):[number,number,number]|null{
  const m=v.match(/1\.(\d{1,2})(?:\.(\d{1,2}))?/);
  if(!m)return null;
  return [1,Number(m[1]),m[2]!==undefined?Number(m[2]):-1];
}

function mcVersionMatchesActive(modMc:string,activeMc:string):boolean{
  if(!modMc||!activeMc)return true;
  const a=parseMcTuple(activeMc);
  if(!a)return true;
  const parts=modMc.split(/[---]+/).map(s=>s.trim()).filter(Boolean);
  if(parts.length>=2){
    const lo=parseMcTuple(parts[0]),hi=parseMcTuple(parts[parts.length-1]);
    if(lo&&hi){
      const av=a[1]*100+Math.max(0,a[2]);
      const lv=lo[1]*100+Math.max(0,lo[2]);
      const hv=hi[1]*100+(hi[2]<0?99:hi[2]);
      return av>=lv&&av<=hv;
    }
  }
  const p=parseMcTuple(modMc);
  if(!p)return true;
  return p[1]===a[1];
}

function matchesLibQuery(q:string,tType:LibType,f:LibFile,m?:LibMeta):boolean{
  const mcVer=cleanMcVer(m,f.name);
  const modVer=(m?.version||'').replace(/^v/i,'');
  const loader=m?.loader||'';
  const hay=[
    f.name,
    titleOf(tType,f),
    m?.mod_id||'',
    modVer,
    `v${modVer}`,
    mcVer,
    mcVer?`mc ${mcVer}`:'',
    mcVer?`mc${mcVer}`:'',
    loader,
    LOADER_LABEL[loader]||'',
    (m?.authors||[]).join(' '),
    m?.description||''
  ].join(' ').toLowerCase();
  if(hay.includes(q))return true;

  const qClean=q.replace(/^mc\s*/i,'').trim();
  const qTuple=/^1\.\d{1,2}(?:\.\d{1,2})?$/.test(qClean)?parseMcTuple(qClean):null;
  if(qTuple&&mcVer){
    if(qClean.split('.').length===2){
      const p=parseMcTuple(mcVer);
      if(p&&p[1]===qTuple[1])return true;
    }else if(mcVer.includes('x')||mcVer.includes('-')||mcVer.includes('+')){
      return mcVersionMatchesActive(mcVer,qClean);
    }
  }
  return false;
}

function cmpMcVerDesc(a:string,b:string):number{
  if(!a&&!b)return 0;
  if(!a)return 1;
  if(!b)return -1;
  const pa=parseMcTuple(a),pb=parseMcTuple(b);
  if(pa&&pb){
    if(pb[1]!==pa[1])return pb[1]-pa[1];
    return Math.max(0,pb[2])-Math.max(0,pa[2]);
  }
  return b.localeCompare(a);
}

function syncLibContextPill(){
  const ico=$<HTMLImageElement>('libCtxIco');
  const name=$('libCtxName');
  const btn=$('libCtxBtn');
  const list=$('libCtxList');
  const combo=selectedCombo()||activeProfile();
  const ld=combo?.loader||selectedLoader||'vanilla';
  const mc=combo?.mc_version||selectedMc||'';
  if(ico)ico.src=LOADER_ICON[ld]||LOADER_ICON.vanilla;
  if(name)name.textContent=mc?`${loaderLabel(ld)} ${mc}`:loaderLabel(ld);
  if(btn){
    const basePath=sysInfo.game_dir_display.replace(/[/\\]+$/,'');
    const sep=sysInfo.os==='windows'?'\\':'/';
    btn.title=`${basePath}${sep}${LIB_DIR[libType]}`;
  }
  if(list){
    const sorted=[...profiles].sort((x,y)=>cmpMcVerDesc(x.mc_version,y.mc_version)||x.loader.localeCompare(y.loader));
    const items=sorted.map(p=>{
      const on=combo?p.id===combo.id:(p.loader===ld&&p.mc_version===mc);
      const lico=LOADER_ICON[p.loader]||LOADER_ICON.vanilla;
      return `<button type="button" class="${on?'sel':''}" data-prof-id="${esc(p.id)}" aria-selected="${on}">
        <span class="prof-opt-main"><img src="${esc(lico)}" alt=""><span class="prof-opt-tx"><b>${esc(loaderLabel(p.loader))}</b><small>${esc(p.mc_version)}</small></span></span>
        ${on?`<span class="dd-check">${icon('checkMini',13)}</span>`:''}
      </button>`;
    }).join('');
    list.innerHTML=items+`<button type="button" class="prof-opt-add" data-prof-more="1"><span class="prof-opt-main">${icon('plus',13)}<span>${esc(t('lib_prof_install'))}</span></span></button>`;
  }
}

function issueOf(tType:LibType,f:LibFile):string{
  if(!f.enabled)return '';
  const miss=missingOf(tType,f);
  if(miss.length)return t('lib_missing_dep').replace('{deps}',miss.join(', '));
  const m=metaOf(tType,f);
  const combo=selectedCombo()||activeProfile();
  const actLd=(combo?.loader||selectedLoader||'vanilla').toLowerCase();
  const actMc=combo?.mc_version||selectedMc||'';
  if(tType==='mod'){
    const modLd=(m?.loader||'').toLowerCase();
    const fabricGroup=actLd==='fabric'||actLd==='quilt';
    const forgeGroup=actLd==='forge'||actLd==='neoforge';
    if(modLd&&actLd!=='vanilla'){
      if((fabricGroup&&(modLd==='forge'||modLd==='neoforge'))||(forgeGroup&&(modLd==='fabric'||modLd==='quilt'))||(actLd==='forge'&&modLd==='neoforge')||(actLd==='neoforge'&&modLd==='forge')){
        return t('lib_wrong_loader').replace('{loader}',LOADER_LABEL[modLd]||modLd).replace('{active}',loaderLabel(actLd));
      }
    }
    const modMc=cleanMcVer(m,f.name);
    if(modMc&&actMc&&!mcVersionMatchesActive(modMc,actMc)){
      return t('lib_wrong_mc').replace('{mc}',modMc).replace('{active}',actMc);
    }
  }
  return '';
}

function cleanModDesc(raw:string):string{
  return raw.replace(/§[0-9a-fk-or]/gi,'').replace(/\s+/g,' ').trim();
}

function paintLib(){
  const tType=libType;
  const files=libFiles[tType];
  const grid=$('libGrid');
  syncLibContextPill();
  if(!files){libSkeleton();return}

  const enabled=files.filter(f=>f.enabled).length;
  const warn=files.filter(f=>issueOf(tType,f)!=='').length;
  if(libFilter==='missing'&&warn===0){
    libFilter='all';
    document.querySelectorAll<HTMLElement>('#libFilterPills button[data-filter]').forEach(x=>x.classList.toggle('on',x.dataset.filter==='all'));
  }

  const q=libQuery.trim().toLowerCase();
  let rows=files.filter(f=>{
    const m=metaOf(tType,f);
    if(q&&!matchesLibQuery(q,tType,f,m))return false;
    if(libFilter==='enabled'&&!f.enabled)return false;
    if(libFilter==='disabled'&&f.enabled)return false;
    if(libFilter==='missing'&&issueOf(tType,f)==='')return false;
    if(libLoader!=='all'&&(m?.loader||'')!==libLoader)return false;
    return true;
  });

  rows=[...rows].sort((a,b)=>{
    if(libSortMode==='mcver')return cmpMcVerDesc(cleanMcVer(metaOf(tType,a),a.name),cleanMcVer(metaOf(tType,b),b.name))||titleOf(tType,a).localeCompare(titleOf(tType,b));
    if(libSortMode==='size')return b.size-a.size;
    if(libSortMode==='recent')return (b.modified||0)-(a.modified||0);
    if(libSortMode==='loader')return (metaOf(tType,a)?.loader||'').localeCompare(metaOf(tType,b)?.loader||'')||titleOf(tType,a).localeCompare(titleOf(tType,b));
    return titleOf(tType,a).localeCompare(titleOf(tType,b));
  });

  $(LIB_COUNT[tType]).textContent=String(files.length);
  $('fAll').textContent=String(files.length);
  $('fOn').textContent=String(enabled);
  $('fOff').textContent=String(files.length-enabled);
  $('fMiss').textContent=String(warn);
  const warnPill=$('libWarnPill');
  if(warnPill)warnPill.hidden=warn===0;

  const total=LIB_TYPES.reduce((n,x)=>n+(libFiles[x]?.length||0),0);
  if($('statMods'))$('statMods').textContent=String(total);
  LIB_TYPES.forEach(x=>{if(QC[x])$(QC[x]).textContent=String(libFiles[x]?.length||0)});

  const loaders=[...new Set(files.map(f=>metaOf(tType,f)?.loader||'').filter(Boolean))].sort();
  if(libLoader!=='all'&&!loaders.includes(libLoader))libLoader='all';
  const chips=$('libLoaderChips');
  if(chips){
    chips.hidden=loaders.length<=1;
    chips.innerHTML=loaders.length>1?[
      `<button type="button" class="lc-loader-chip${libLoader==='all'?' on':''}" data-loader="all">${esc(t('lib_f_all'))}</button>`,
      ...loaders.map(l=>{
        const lico=LOADER_ICON[l]||'';
        return `<button type="button" class="lc-loader-chip${libLoader===l?' on':''}" data-loader="${esc(l)}">${lico?`<img src="${esc(lico)}" alt="">`:''}${esc(LOADER_LABEL[l]||l)}</button>`;
      })
    ].join(''):'';
  }

  if(!files.length){libEmpty(tType==='resourcepack'?t('lib_empty_rp'):tType==='shaderpack'?t('lib_empty_shaders'):t('lib_empty_mods'),t('lib_empty_hint'));return}
  if(!rows.length){libEmpty(t('disc_empty_title'),t('disc_empty_hint'));return}

  const combo=selectedCombo()||activeProfile();
  const actMc=combo?.mc_version||selectedMc||'';

  grid.innerHTML=rows.map(f=>{
    const m=metaOf(tType,f);
    const iconUrl=m?.icon_url||'';
    const title=titleOf(tType,f);
    const issue=issueOf(tType,f);
    const glyph=tType==='resourcepack'?'package':tType==='shaderpack'?'sparkle':'cube';
    const loader=m?.loader||'';
    const rawVer=(m?.version||'').replace(/^v/i,'').trim();
    const mcVer=cleanMcVer(m,f.name);
    const ver=rawVer&&rawVer!==mcVer?rawVer:'';
    const authors=(m?.authors||[]).slice(0,2).join(', ');
    const lico=LOADER_ICON[loader]||'';
    const loaderName=loader?LOADER_LABEL[loader]||loader:'';
    const desc=cleanModDesc(m?.description||'')||stripped(f.name);
    const mcMismatch=!!(f.enabled&&tType==='mod'&&mcVer&&actMc&&!mcVersionMatchesActive(mcVer,actMc));
    const vDisp=ver?(/^[0-9]/.test(ver)?`v${ver}`:ver):'';
    const verHtml=mcVer&&vDisp
      ?`<span class="cr-mc${mcMismatch?' mismatch':''}">MC ${esc(mcVer)}</span><span class="cr-sep">·</span><span class="cr-vsub">${esc(vDisp)}</span>`
      :mcVer
      ?`<span class="cr-mc${mcMismatch?' mismatch':''}">MC ${esc(mcVer)}</span>`
      :`<span>${esc(vDisp||(loaderName||'-'))}</span>`;
    const safeIco=safeImgUrl(iconUrl,true);
    return `<div class="clean-row${f.enabled?'':' off'}" title="${esc(stripped(f.name))}">
      <span class="cr-ico">${safeIco?`<img src="${esc(safeIco)}" alt="" loading="lazy">`:`${icon(glyph,19)}`}</span>
      <div class="cr-main">
        <div class="cr-title"><b>${esc(title)}</b>${authors?`<span>${esc(authors)}</span>`:''}</div>
        ${issue?`<div class="cr-warn">${icon('warning',13)}<span>${esc(issue)}</span></div>`:`<div class="cr-desc">${esc(desc)}</div>`}
      </div>
      <div class="cr-ver">${lico?`<img src="${esc(lico)}" alt="">`:''}${verHtml}</div>
      <div class="cr-size">${fmtSize(f.size)}</div>
      <div class="cr-acts">
        <button type="button" class="cr-del" data-del="${esc(f.name)}" title="${esc(t('btn_remove'))}">${icon('trash',14)}</button>
        <button type="button" class="ice-sw${f.enabled?' on':''}" data-toggle="${esc(f.name)}" role="switch" aria-checked="${f.enabled}" title="${esc(f.enabled?t('btn_disable'):t('btn_enable'))}"><i></i></button>
      </div>
    </div>`;
  }).join('');
}

/* Chữ ký của danh sách file - so sánh mỗi lần mở Library (và khi poll) để tự
   nhận diện file mới/xoá/đổi tên, tự refresh metadata như nút Rescan cũ.
   Không gọi lại Modrinth meta khi danh sách không đổi. */
function libSig(files:LibFile[]):string{
  return files.map(f=>`${f.name}\u0000${f.size}\u0000${f.modified}\u0000${f.enabled?1:0}`).join('\u0001');
}

async function refreshLib(kind:LibType,force=false){
  const ep=libEpoch;
  if(!libFiles[kind])libSkeleton();
  let changed=false;
  try{
    const fresh=await invoke<LibFile[]>('list_mods',{ptype:kind});
    if(ep!==libEpoch)return;
    const external=!!libFiles[kind]&&libSig(libFiles[kind]!)!==libSig(fresh);
    changed=!libFiles[kind]||external;
    if(force||changed){
      libFiles[kind]=fresh;
      libMeta[kind]=undefined;libMissing[kind]=undefined;
    }
    paintLib();
  }catch{
    if(ep!==libEpoch)return;
    libFiles[kind]=[];libMeta[kind]=undefined;libMissing[kind]=undefined;
    paintLib();
    libEmpty(t('lib_err_title'),t('lib_err_desc'));
    return;
  }
  if(force||changed){
    try{
      const [meta,miss]=await Promise.all([
        invoke<Record<string,LibMeta>>('list_mods_meta',{ptype:kind}),
        invoke<Record<string,string[]>>('missing_mod_depends',{ptype:kind}).catch(()=>({}))
      ]);
      if(ep!==libEpoch)return;
      libMeta[kind]=meta;libMissing[kind]=miss;
      paintLib();
      if(kind===discType){paintCatalog();syncCatDetInstall()}
    }catch{/* keep file list visible if meta lookup fails */}
  }
}

function setGameRunningMode(active:boolean){
  running=active;
  document.documentElement.dataset.gameRunning=active?'1':'';
}
function startLibAuto(){
  stopLibAuto();
  libAutoTimer=window.setInterval(()=>{
    if(document.hidden||running)return;
    if(!document.getElementById('page-library')?.classList.contains('active'))return;
    void refreshLib(libType);
  },LIB_AUTO_MS);
}
function stopLibAuto(){
  if(libAutoTimer!==undefined){clearInterval(libAutoTimer);libAutoTimer=undefined}
}

interface McOptions{ render_distance:number; simulation_distance:number; max_fps:number; fov_deg:number; gamma:number; graphics_mode:number; enable_vsync:boolean; lang:string; prioritize_chunk_updates?:number; biome_blend_radius?:number; entity_distance_scaling?:number; cloud_range?:number; entity_shadows?:boolean; ambient_occlusion?:boolean; render_clouds?:boolean; particles?:number; mipmap_levels?:number; exists:boolean }
let mcOpts:McOptions={render_distance:12,simulation_distance:8,max_fps:120,fov_deg:70,gamma:1,graphics_mode:1,enable_vsync:true,lang:'en_us',exists:false};

/* ---- Minecraft options.txt deep sync ---- */
function fmtBiomeBlend(r:number):string{
  if(r<=0)return '0';
  const side=r*2+1;
  return `${side}×${side}`;
}
function renderMcOptions(){
  const setR=(id:string,v:number)=>{const el=$<HTMLInputElement>(id);if(el)el.value=String(v)};
  const rd=mcOpts.render_distance??12;
  const sd=mcOpts.simulation_distance??8;
  const fps=mcOpts.max_fps??120;
  const gfx=mcOpts.graphics_mode??1;
  const chunkMode=mcOpts.prioritize_chunk_updates??1;
  const entPct=Math.round((mcOpts.entity_distance_scaling??0.75)*100);
  const biome=mcOpts.biome_blend_radius??2;
  const cloudR=mcOpts.cloud_range??32;
  const part=mcOpts.particles??0;
  const mip=mcOpts.mipmap_levels??4;
  const vsync=mcOpts.enable_vsync!==false;
  const ao=mcOpts.ambient_occlusion!==false;
  const shadows=mcOpts.entity_shadows!==false;
  const clouds=mcOpts.render_clouds!==false;

  setR('mcRenderRange',rd);
  setText('mcRenderVal',`${rd} chunks`);
  setR('perfRenderRange',rd);
  setText('perfRenderVal',`${rd} chunks`);

  setR('mcSimRange',sd);
  setText('mcSimVal',`${sd} chunks`);
  setR('perfSimRange',sd);
  setText('perfSimVal',`${sd} chunks`);

  setR('mcFpsRange',fps);
  const fpsAuto=fps>=260;
  const fpsTxt=fpsAuto?`${t('set_auto')} (∞)`:String(fps);
  setText('mcFpsVal',fpsTxt);
  setR('perfFpsRange',fps);
  setText('perfFpsVal',fpsTxt);
  const fpsAutoBtn=$('perfFpsAutoBtn');
  if(fpsAutoBtn){
    fpsAutoBtn.classList.toggle('btn-primary',fpsAuto);
    fpsAutoBtn.classList.toggle('btn-ghost',!fpsAuto);
  }

  setR('mcFovRange',mcOpts.fov_deg);
  setText('mcFovVal',`${mcOpts.fov_deg}°`);
  const gPct=Math.round((mcOpts.gamma||0)*100);
  setR('mcGammaRange',gPct);
  setText('mcGammaVal',gPct>=450?t('mc_gamma_full'):`${gPct}%`);

  setR('perfEntityRange',entPct);
  setText('perfEntityVal',`${entPct}%`);
  setR('perfBiomeRange',biome);
  setText('perfBiomeVal',fmtBiomeBlend(biome));
  setR('perfCloudRange',cloudR);
  setText('perfCloudVal',`${cloudR} chunks`);

  document.querySelectorAll<HTMLButtonElement>('#mcGfxSeg button').forEach(b=>b.classList.toggle('active',Number(b.dataset.gfx)===gfx));
  document.querySelectorAll<HTMLButtonElement>('#perfGfxSeg button').forEach(b=>b.classList.toggle('active',Number(b.dataset.pgfx)===gfx));
  document.querySelectorAll<HTMLButtonElement>('#perfChunkSeg button').forEach(b=>b.classList.toggle('active',Number(b.dataset.chunk)===chunkMode));
  document.querySelectorAll<HTMLButtonElement>('#perfPartSeg button').forEach(b=>b.classList.toggle('active',Number(b.dataset.ppart)===part));
  document.querySelectorAll<HTMLButtonElement>('#perfMipmapSeg button').forEach(b=>b.classList.toggle('active',Number(b.dataset.pmip)===mip));

  const sw=(id:string,on:boolean)=>{const el=$(id);if(!el)return;el.classList.toggle('on',on);el.setAttribute('aria-checked',String(on))};
  sw('perfVsyncToggle',vsync);
  sw('perfAoToggle',ao);
  sw('perfShadowsToggle',shadows);
  sw('perfCloudsToggle',clouds);
}
async function loadMcOptions(){
  try{mcOpts=await invoke<McOptions>('get_mc_options');renderMcOptions()}catch{/* ignore in browser */}
}
function saveMcOptionsNow():Promise<void>{
  return invoke<McOptions>('set_mc_options',{opts:mcOpts}).then(o=>{mcOpts=o;renderMcOptions()}).catch(e=>{toast(String(e),true);throw e});
}
$('mcRenderRange')?.addEventListener('input',e=>{mcOpts.render_distance=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('mcRenderRange')?.addEventListener('change',saveMcOptionsNow);
$('mcSimRange')?.addEventListener('input',e=>{mcOpts.simulation_distance=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('mcSimRange')?.addEventListener('change',saveMcOptionsNow);
$('mcFpsRange')?.addEventListener('input',e=>{mcOpts.max_fps=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('mcFpsRange')?.addEventListener('change',saveMcOptionsNow);
$('mcFovRange')?.addEventListener('input',e=>{mcOpts.fov_deg=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('mcFovRange')?.addEventListener('change',saveMcOptionsNow);
$('mcGammaRange')?.addEventListener('input',e=>{mcOpts.gamma=Number((e.target as HTMLInputElement).value)/100;renderMcOptions()});
$('mcGammaRange')?.addEventListener('change',saveMcOptionsNow);
$('mcGfxSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-gfx]');
  if(!b)return;
  mcOpts.graphics_mode=Number(b.dataset.gfx)||0;
  renderMcOptions();saveMcOptionsNow();
});
async function toggleUltraPerformance(wantEnable:boolean){
  if(wantEnable){
    const ok=await showConfirm(
      t('perf_ultra_warn_title'),
      t('perf_ultra_warn_body'),
      t('perf_level_ultra'),
      true,
    );
    if(!ok){
      renderSettings();
      return;
    }
    try{
      if(hasTauri){
        mcOpts=await invoke<McOptions>('set_ultra_performance',{enable:true});
        settings=await invoke<Settings>('get_settings');
      }else if(settings){
        if(!settings.perf_ultra||!settings.perf_ultra_backup){
          settings.perf_ultra_backup={...mcOpts};
        }
        settings.perf_ultra=true;
        mcOpts={...mcOpts,render_distance:8,simulation_distance:Math.min(mcOpts.simulation_distance,6),graphics_mode:0,particles:2,entity_shadows:false,ambient_occlusion:false,render_clouds:false,mipmap_levels:1,biome_blend_radius:0,enable_vsync:false,max_fps:Math.max(mcOpts.max_fps,260)};
      }
      renderMcOptions();
      renderSettings();
    }catch(err){
      toast(String(err),true);
    }
  }else{
    try{
      if(hasTauri){
        mcOpts=await invoke<McOptions>('set_ultra_performance',{enable:false});
        settings=await invoke<Settings>('get_settings');
      }else if(settings){
        if(settings.perf_ultra_backup){
          mcOpts={...settings.perf_ultra_backup};
        }else{
          mcOpts={...mcOpts,render_distance:12,graphics_mode:1,particles:0,entity_shadows:true,ambient_occlusion:true,render_clouds:true,mipmap_levels:4,biome_blend_radius:2,enable_vsync:true};
        }
        settings.perf_ultra=false;
        settings.perf_ultra_backup=null;
      }
      renderMcOptions();
      renderSettings();
    }catch(err){
      toast(String(err),true);
    }
  }
}

$('mcUltraBtn')?.addEventListener('click',()=>{
  void toggleUltraPerformance(!settings?.perf_ultra);
});
$('mcSyncLang')?.addEventListener('click',()=>{
  const map:Record<string,string>={vi:'vi_vn','en-GB':'en_gb',ja:'ja_jp',ko:'ko_kr','zh-CN':'zh_cn','zh-TW':'zh_tw',es:'es_es',fr:'fr_fr',de:'de_de',ru:'ru_ru','pt-BR':'pt_br',id:'id_id',th:'th_th',tr:'tr_tr',pl:'pl_pl',it:'it_it',nl:'nl_nl',uk:'uk_ua',sv:'sv_se'};
  mcOpts.lang=map[getLang()]||'en_us';
  saveMcOptionsNow();
  toast(tf('set_lang_synced',{lang:mcOpts.lang}));
});

function setLibTab(tab:string){
  libType=(tab==='rp'?'resourcepack':tab==='shaders'?'shaderpack':'mod');
  document.querySelectorAll<HTMLButtonElement>('#page-library .lc-tab').forEach(x=>{
    const on=x.dataset.tab===tab;
    x.classList.toggle('active',on);
    x.setAttribute('aria-selected',String(on));
  });
  libQuery='';libFilter='all';libLoader='all';
  const si=$<HTMLInputElement>('libSearch');if(si)si.value='';
  document.querySelectorAll<HTMLElement>('#libFilterPills button[data-filter]').forEach(b=>b.classList.toggle('on',b.dataset.filter==='all'));
  const g=$('libGrid');if(g)g.scrollTop=0;
  syncLibContextPill();
  void refreshLib(libType);
}
document.querySelectorAll<HTMLButtonElement>('#page-library .lc-tab').forEach(b=>b.addEventListener('click',()=>setLibTab(b.dataset.tab||'mods')));
$('libOpenDir')?.addEventListener('click',()=>void invoke('open_mods_dir',{ptype:libType}).catch(err=>toast(String(err),true)));
const libCtxDd=$('libCtxDd'),libCtxBtn=$('libCtxBtn'),libCtxMenu=$('libCtxMenu');
function closeLibCtx(){libCtxDd?.classList.remove('open');libCtxMenu?.classList.remove('open');libCtxBtn?.setAttribute('aria-expanded','false')}
libCtxBtn?.addEventListener('click',e=>{
  e.stopPropagation();
  syncLibContextPill();
  const open=!libCtxMenu?.classList.contains('open');
  libCtxDd?.classList.toggle('open',open);
  libCtxMenu?.classList.toggle('open',open);
  libCtxBtn.setAttribute('aria-expanded',String(open));
});
$('libCtxList')?.addEventListener('click',e=>{
  const addBtn=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-prof-more]');
  if(addBtn){closeLibCtx();goPage('versions');return}
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-prof-id]');
  if(!b)return;
  const pid=b.dataset.profId||'';
  const prof=profiles.find(p=>p.id===pid);
  closeLibCtx();
  if(!prof)return;
  selectedLoader=prof.loader;
  selectedMc=prof.mc_version;
  $('qVerLabel').textContent=selectedMc||t('label_pick_ver');
  renderQLoaders();
  renderQVers();
  renderHero();
  void activateInstalledSelection();
});
document.addEventListener('click',e=>{if(!libCtxDd?.contains(e.target as Node))closeLibCtx()});

/* ---- events ---- */
$('libGrid')?.addEventListener('click',e=>{
  const el=e.target as HTMLElement;
  const od=el.closest<HTMLButtonElement>('button[data-open-disc]');
  if(od){openDiscover(od.dataset.openDisc as LibType);return}
  const tg=el.closest<HTMLButtonElement>('button[data-toggle]');
  if(tg){
    const name=tg.dataset.toggle||'';
    void invoke<string>('toggle_mod',{ptype:libType,filename:name}).then(()=>{
      libFiles[libType]=undefined;libMeta[libType]=undefined;libMissing[libType]=undefined;
      toast(tf(name.endsWith('.disabled')?'lib_enabled':'lib_disabled',{name:stripped(name)}));
      return refreshLib(libType,true);
    }).catch(err=>toast(String(err),true));
    return;
  }
  const del=el.closest<HTMLButtonElement>('button[data-del]');
  if(del){
    const name=del.dataset.del||'';
    void (async()=>{
      const ok=await showConfirm(t('lib_del_title'),stripped(name),t('confirm_delete'),true);
      if(!ok)return;
      try{
        const entry=await invoke<{id:string;ptype:string;name:string}>('delete_mod',{ptype:libType,filename:name});
        libFiles[libType]=undefined;libMeta[libType]=undefined;libMissing[libType]=undefined;
        await refreshLib(libType,true);
        toast(tf('lib_removed',{name:stripped(entry.name)}),false,6000,{label:t('btn_undo'),onClick:()=>{
          const ptype=(LIB_TYPES.includes(entry.ptype as LibType)?entry.ptype:libType) as LibType;
          void invoke<string>('undo_delete_mod',{ptype,id:entry.id}).then(restored=>{
            libFiles[ptype]=undefined;libMeta[ptype]=undefined;libMissing[ptype]=undefined;
            toast(tf('lib_restored',{name:stripped(restored)}));
            return refreshLib(ptype,true);
          }).catch(err=>toast(String(err),true));
        }});
      }catch(err){toast(String(err),true)}
    })();
    return;
  }
});

$('libSearch')?.addEventListener('input',e=>{libQuery=(e.target as HTMLInputElement).value;paintLib()});

document.querySelectorAll<HTMLElement>('#libFilterPills button[data-filter]').forEach(b=>b.addEventListener('click',()=>{
  libFilter=b.dataset.filter||'all';
  document.querySelectorAll<HTMLElement>('#libFilterPills button[data-filter]').forEach(x=>x.classList.toggle('on',x===b));
  paintLib();
}));

$('libLoaderChips')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-loader]');
  if(!b)return;
  const picked=b.dataset.loader||'all';
  libLoader=libLoader===picked?'all':picked;
  paintLib();
});

// sort dropdown
const libSortBtn=$('libSortBtn'),libSortMenu=$('libSortMenu');
libSortBtn?.addEventListener('click',e=>{
  e.stopPropagation();
  const open=libSortMenu.classList.toggle('open');
  libSortBtn.setAttribute('aria-expanded',String(open));
});
libSortMenu?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-sort]');
  if(!b)return;
  libSortMode=b.dataset.sort||'name';
  libSortMenu.querySelectorAll('button').forEach(x=>x.classList.toggle('sel',x===b));
  $('libSortLabel').textContent=b.textContent||t('srv_sort_name');
  libSortMenu.classList.remove('open');
  libSortBtn.setAttribute('aria-expanded','false');
  paintLib();
});
document.addEventListener('click',()=>{libSortMenu?.classList.remove('open');libSortBtn?.setAttribute('aria-expanded','false')});

$('libImport')?.addEventListener('click',()=>void importFiles(libType));

async function exportContent(){
  try{
    const res=await invoke<{cancelled:boolean;count:number;display_path?:string}>('export_content',{ptype:libType});
    if(!res.cancelled){
      toast(tf('lib_exported',{count:res.count,path:res.display_path||'archive.zip'}));
    }
  }catch(e){toast(String(e),true)}
}

/* ---- compact "..." menu: enableAll / disableAll / export / rescan / dedupe ---- */
const libMoreBtn=$('libMoreBtn'),libMoreMenu=$('libMoreMenu');
libMoreBtn?.addEventListener('click',e=>{
  e.stopPropagation();
  const open=libMoreMenu.classList.toggle('open');
  libMoreBtn.setAttribute('aria-expanded',String(open));
});
document.addEventListener('click',()=>{libMoreMenu?.classList.remove('open');libMoreBtn?.setAttribute('aria-expanded','false')});
libMoreMenu?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-act]');
  if(!b)return;
  libMoreMenu.classList.remove('open');libMoreBtn?.setAttribute('aria-expanded','false');
  const act=b.dataset.act;
  if(act==='folder')void invoke('open_mods_dir',{ptype:libType}).catch(err=>toast(String(err),true));
  else if(act==='enableAll'||act==='disableAll'){
    const enable=act==='enableAll';
    void invoke<[number,number]>('toggle_all_mods',{ptype:libType,enable}).then(([changed])=>{
      libFiles[libType]=undefined;libMeta[libType]=undefined;libMissing[libType]=undefined;
      toast(changed?tf(enable?'lib_enabled':'lib_disabled',{name:String(changed)}):t('lib_nothing_changed'));
      return refreshLib(libType,true);
    }).catch(err=>toast(String(err),true));
  }else if(act==='export'){
    void exportContent();
  }else if(act==='rescan'){
    toast(t('lib_rescanning'));
    void invoke<number>('rescan_mods_meta',{ptype:libType}).then(n=>{
      libFiles[libType]=undefined;libMeta[libType]=undefined;libMissing[libType]=undefined;
      toast(tf('lib_rescanned',{count:n}));
      return refreshLib(libType,true);
    }).catch(err=>toast(String(err),true));
  }else if(act==='dedupe'){
    void invoke<number>('dedupe_mods',{ptype:libType}).then(n=>{
      if(!n){toast(t('lib_no_dupes'));return}
      libFiles[libType]=undefined;libMeta[libType]=undefined;libMissing[libType]=undefined;
      toast(tf('lib_dupes_moved',{count:n}));
      return refreshLib(libType,true);
    }).catch(err=>toast(String(err),true));
  }
});

async function importFiles(ptype:string){
  try{
    const files=await invoke<string[]>('import_file',{ptype});
    toast(files?.length?tf('lib_imported',{count:files.length}):t('lib_no_files'));
    libFiles[ptype]=undefined;libMeta[ptype]=undefined;libMissing[ptype]=undefined;
    await refreshLib(ptype as LibType,true);
  }catch(e){toast(String(e),true)}
}

const libDrop=$('libDrop');
/* Native Tauri drag-and-drop (zero base64 IPC / safe for large resourcepacks & shaders). */
function setupNativeDrop(){
  if(!hasTauri||!libDrop)return;
  try{
    void getCurrentWebview().onDragDropEvent(ev=>{
      const onLib=document.getElementById('page-library')?.classList.contains('active');
      if(ev.payload.type==='enter'||ev.payload.type==='over'){
        if(onLib)libDrop.classList.add('over');
      }else if(ev.payload.type==='leave'){
        libDrop.classList.remove('over');
      }else if(ev.payload.type==='drop'){
        libDrop.classList.remove('over');
        if(!onLib||!ev.payload.paths?.length)return;
        const kind=libType as LibType;
        void invoke<string[]>('import_paths',{ptype:kind,paths:ev.payload.paths}).then(added=>{
          libFiles[kind]=undefined;libMeta[kind]=undefined;libMissing[kind]=undefined;
          toast(tf('lib_imported',{n:added.length}));
          return refreshLib(kind,true);
        }).catch(err=>toast(String(err),true));
      }
    });
  }catch{/* fallback to HTML5 drop in plain browser */}
}

/* HTML5 drag-drop fallback for plain browser dev preview */
let libDragDepth=0;
if(libDrop&&!hasTauri){
  const stop=(e:DragEvent)=>{e.preventDefault();e.stopPropagation()};
  libDrop.addEventListener('dragenter',e=>{stop(e);libDragDepth++;libDrop.classList.add('over')});
  libDrop.addEventListener('dragover',e=>{stop(e);if(e.dataTransfer)e.dataTransfer.dropEffect='copy'});
  libDrop.addEventListener('dragleave',e=>{stop(e);if(--libDragDepth<=0){libDragDepth=0;libDrop.classList.remove('over')}});
  libDrop.addEventListener('drop',e=>{
    stop(e);libDragDepth=0;libDrop.classList.remove('over');
    const files=Array.from(e.dataTransfer?.files||[]);
    if(!files.length)return;
    void (async()=>{
      let ok=0;
      for(const f of files){
        try{
          const bytes=new Uint8Array(await f.arrayBuffer());
          let bin='';for(let i=0;i<bytes.length;i++)bin+=String.fromCharCode(bytes[i]);
          await invoke('import_data',{ptype:libType,filename:f.name,data_b64:btoa(bin)});
          ok++;
        }catch(err){toast(String(err),true)}
      }
      if(ok){
        const kind=libType as LibType;
        libFiles[kind]=undefined;libMeta[kind]=undefined;libMissing[kind]=undefined;
        await refreshLib(kind,true);
        toast(tf('lib_imported',{n:ok}));
      }
    })();
  });
}

const G1GC_PRESET='-XX:+UseG1GC -XX:MaxGCPauseMillis=50 -XX:+UseStringDeduplication';

interface PerfPreview{
  hw:{ ram_gb:number; cores:number; tier:'low'|'mid'|'high'; gpu_vendors:string[]; os:string };
  heap_mb:number;
  java_major?:number;
  jvm_flags:string[];
  env:Array<[string,string]>;
  renderer:'hardware'|'software'|'unknown';
  suggest_ultra:boolean;
}

let perfPreview:PerfPreview|null=null;

function detectActivePerfPreset():'ultra'|'auto'|'lowram'|'zgc'|'custom'{
  if(!settings)return 'auto';
  if(settings.perf_ultra)return 'ultra';
  const gc=(settings.perf_gc_mode||'g1').toLowerCase();
  const pause=settings.perf_gc_pause_ms||50;
  const xms=(settings.perf_xms_mode||'auto').toLowerCase();
  const dedup=settings.perf_str_dedup!==false;
  const chdr=settings.perf_compact_headers!==false;
  const scache=settings.perf_shader_cache_gb||4;
  const glt=settings.perf_glthread!==false;
  const onl=(settings.perf_on_launch||'keep').toLowerCase();
  const autoRam=settings.ram_auto!==false;
  const allGroups=settings.perf_jvm!==false&&settings.perf_gpu_env!==false&&settings.perf_priority!==false&&settings.perf_mc_options!==false;
  if(!allGroups)return 'custom';
  if(gc==='zgc'&&xms==='half'&&dedup&&chdr)return 'zgc';
  if(gc==='g1'&&pause===35&&xms==='quarter'&&onl==='minimize')return 'lowram';
  if(autoRam&&gc==='g1'&&pause===50&&xms==='auto'&&dedup&&chdr&&scache===4&&glt&&onl==='keep')return 'auto';
  return 'custom';
}

function renderPerfPreview(){
  const p=perfPreview;
  if(!p){
    setText('perfHwSummary',`${sysInfo.total_ram_gb} GB RAM · ${sysInfo.os}`);
    return;
  }
  const gpus=p.hw.gpu_vendors.length?p.hw.gpu_vendors.join(', '):'-';
  const jv=p.java_major?` · Java ${p.java_major}`:'';
  setText(
    'perfHwSummary',
    `${p.hw.ram_gb} GB RAM · ${p.hw.cores} cores · tier=${p.hw.tier.toUpperCase()} · gpu=${gpus} · os=${p.hw.os}${jv} · gl=${p.renderer}`,
  );
  const userExtra=(settings?.jvm_args||'').trim();
  const fullFlags=[...p.jvm_flags,...(userExtra?[userExtra]:[])].join(' ');
  setText('perfFlagsCode',fullFlags||'-');
  const envText=p.env.length?p.env.map(([k,v])=>`${k}=${v}`).join('\n'):'-';
  setText('perfEnvCode',envText);
  const swHint=$('perfSoftwareHint');
  if(swHint)swHint.hidden=!p.suggest_ultra;
}

async function refreshPerfPreview(){
  if(!hasTauri){
    renderPerfPreview();
    return;
  }
  try{
    perfPreview=await invoke<PerfPreview>('perf_preview');
    renderPerfPreview();
    renderSettings();
  }catch{/* ignore in browser preview */}
}

function saveSettingsNow(){
  if(!settings)return;
  void invoke('set_settings',{newSettings:settings}).catch(err=>toast(String(err),true));
}

function renderSystemInfo(){
  const osLabel=sysInfo.os==='macos'?'macOS':sysInfo.os==='windows'?'Windows':'Linux';
  const ver=`v${sysInfo.version||'0.2.2-beta'}`;
  setText('gameDirCode',sysInfo.game_dir_display);
  setText('dataDirCode',sysInfo.data_dir_display);
  setText('aboutPlatform',`${osLabel} (${sysInfo.arch})`);
  setText('aboutVersion',ver);
  setText('appVer',ver);
  const av=$('appVer');if(av)av.title=`RimeLauncher ${ver}`;
  setText('ramSystemNote',`${t('set_ram_note')} (${sysInfo.total_ram_gb} GB · max ${sysInfo.max_ram_gb} GB)`);
  const rr=$<HTMLInputElement>('ramRange');
  if(rr)rr.max=String(sysInfo.max_ram_gb);
  document.documentElement.dataset.os=sysInfo.os;
}

async function refreshSystemInfo(){
  try{
    sysInfo=await invoke<SystemInfo>('get_system_info');
    renderSystemInfo();
    await refreshPerfPreview();
    renderSettings();
    paintLib();
  }catch{/* ignore in browser preview */}
}

function setSw(id:string,on:boolean){
  const el=$(id);
  if(!el)return;
  el.classList.toggle('on',on);
  el.setAttribute('aria-checked',String(on));
}

function renderSettings(){
  if(!settings)return;
  const autoRam=settings.ram_auto!==false;
  const autoGb=perfPreview?Math.round((perfPreview.heap_mb/1024)*10)/10:Math.min(sysInfo.max_ram_gb,Math.max(1,settings.ram_gb));
  const effRam=autoRam?autoGb:settings.ram_gb;
  const clampedRam=Math.min(sysInfo.max_ram_gb,Math.max(1,effRam));
  const rr=$<HTMLInputElement>('ramRange');
  if(rr){rr.max=String(sysInfo.max_ram_gb);rr.value=String(clampedRam)}
  const prr=$<HTMLInputElement>('perfRamRange');
  if(prr){prr.max=String(sysInfo.max_ram_gb);prr.value=String(clampedRam)}
  const ramLabel=autoRam?`${clampedRam} GB (${t('set_auto')})`:`${clampedRam} GB`;
  $('ramVal').textContent=ramLabel;
  setText('perfRamVal',ramLabel);
  $('perfRamAutoBtn')?.classList.toggle('btn-primary',autoRam);
  $('perfRamAutoBtn')?.classList.toggle('btn-ghost',!autoRam);

  setSw('fsToggle',settings.fullscreen);
  setSw('discordRpcToggle',settings.discord_rpc!==false);
  setSw('isolateToggle',!!settings.isolate_profiles);
  const pJvm=settings.perf_jvm!==false;
  const pGpu=settings.perf_gpu_env!==false;
  const pPrio=settings.perf_priority!==false;
  const pMc=settings.perf_mc_options!==false;
  const pWinGpu=!!settings.perf_win_gpu_pref;
  const masterOn=pJvm||pGpu||pPrio||pMc;
  setSw('perfMasterToggle',masterOn);
  setSw('perfJvmToggle',pJvm);
  setSw('perfGpuToggle',pGpu&&settings.perf_glthread!==false);
  setSw('perfPrioToggle',pPrio);
  setSw('perfMcOptsToggle',pMc);
  setSw('perfWinGpuToggle',pWinGpu);
  setSw('hwAccelToggle',!!settings.hw_accel);
  setSw('perfStrDedupToggle',settings.perf_str_dedup!==false);
  setSw('perfCompactHdrToggle',settings.perf_compact_headers!==false);

  const gcMode=(settings.perf_gc_mode||'g1').toLowerCase();
  document.querySelectorAll<HTMLButtonElement>('#perfGcSeg button').forEach(b=>b.classList.toggle('active',b.dataset.gc===gcMode));
  const pauseMs=settings.perf_gc_pause_ms||50;
  const pr=$<HTMLInputElement>('perfGcPauseRange');
  if(pr)pr.value=String(pauseMs);
  setText('perfGcPauseVal',`${pauseMs} ms`);
  const pauseRow=$('perfGcPauseRow');
  if(pauseRow)pauseRow.hidden=gcMode!=='g1';

  const xmsMode=(settings.perf_xms_mode||'auto').toLowerCase();
  document.querySelectorAll<HTMLButtonElement>('#perfXmsSeg button').forEach(b=>b.classList.toggle('active',b.dataset.xms===xmsMode));

  const onLaunch=(settings.perf_on_launch||'keep').toLowerCase();
  document.querySelectorAll<HTMLButtonElement>('#perfOnLaunchSeg button').forEach(b=>b.classList.toggle('active',b.dataset.onlaunch===onLaunch));

  const scache=settings.perf_shader_cache_gb||4;
  document.querySelectorAll<HTMLButtonElement>('#perfCacheSeg button').forEach(b=>b.classList.toggle('active',Number(b.dataset.scache)===scache));

  const prime=(settings.perf_prime_mode||'auto').toLowerCase();
  document.querySelectorAll<HTMLButtonElement>('#perfPrimeSeg button').forEach(b=>b.classList.toggle('active',b.dataset.prime===prime));

  const rw=$<HTMLInputElement>('resWidth'),rh=$<HTMLInputElement>('resHeight');
  if(rw)rw.value=settings.resolution?String(settings.resolution[0]):'';
  if(rh)rh.value=settings.resolution?String(settings.resolution[1]):'';
  const jp=$<HTMLInputElement>('javaPathInput');
  if(jp&&document.activeElement!==jp)jp.value=settings.java_path||'';
  const ja=$<HTMLInputElement>('jvmArgsInput');
  if(ja&&document.activeElement!==ja)ja.value=settings.jvm_args||'';
  const ultraOn=!!settings.perf_ultra;
  setSw('perfUltraToggle',ultraOn);
  $('perfUltraBox')?.classList.toggle('active',ultraOn);
  const revBtn=$('perfUltraRevertBtn');
  if(revBtn)revBtn.hidden=!ultraOn;
  const mcUltraBtn=$('mcUltraBtn');
  if(mcUltraBtn){
    mcUltraBtn.textContent=ultraOn?t('perf_ultra_revert'):t('perf_level_ultra');
    mcUltraBtn.classList.toggle('btn-primary',ultraOn);
    mcUltraBtn.classList.toggle('btn-ghost',!ultraOn);
  }

  const activePreset=detectActivePerfPreset();
  document.querySelectorAll<HTMLButtonElement>('#perfPresetGrid button[data-ppreset]').forEach(b=>{
    b.classList.toggle('active',b.dataset.ppreset===activePreset);
  });
  const modeLabel=activePreset==='ultra'?t('perf_level_ultra'):activePreset==='lowram'?t('perf_pre_lowram'):activePreset==='zgc'?t('perf_pre_zgc'):activePreset==='auto'?t('set_auto'):t('perf_mode_custom');
  setText('perfActiveModePill',modeLabel);

  const brOn=settings.bridge_enabled!==false;
  const brTel=settings.bridge_telemetry!==false;
  const brUi=settings.bridge_ingame_ui!==false;
  const brHot=settings.bridge_hot_skin!==false;
  const brHd=settings.bridge_hd_skins!==false;
  const skinSync=settings.skin_p2p_sync!==false;
  const brIv=settings.bridge_interval_ms??1000;
  setSw('bridgeEnabledToggle',brOn);
  $('bridgeSubRows')?.classList.toggle('disabled',!brOn);
  setSw('bridgeTelToggle',brTel);
  setSw('bridgeUiToggle',brUi);
  setSw('bridgeAutoGcToggle',settings.bridge_auto_gc!==false);
  setSw('bridgeHotSkinToggle',brHot);
  setSw('bridgeHdSkinToggle',brHd);
  setSw('bridgeSkinSyncToggle',skinSync);
  setSw('wardP2pSyncToggle',skinSync);
  document.querySelectorAll<HTMLButtonElement>('#bridgeIntervalSeg .seg-btn').forEach(b=>b.classList.toggle('active',Number(b.dataset.biv)===brIv));
  const hotPill=$('wardHotReloadPill');
  if(hotPill)hotPill.hidden=!(running&&brOn&&brHot);

  renderPerfPreview();
}

let bridgeHistory:TelemetrySample[]=[];
let bridgeLastSummary:SessionPerfSummary|null=null;
let bridgeConnected=false;

function renderBridgeLive(sample?:TelemetrySample|null){
  const pill=$('bridgeLivePill');
  const pillTx=$('bridgeLivePillTx');
  const trimBtn=$('bridgeTrimRamBtn') as HTMLButtonElement|null;
  const gpuChip=$('bmGpuChip');
  if(pill)pill.classList.toggle('live',bridgeConnected);
  if(pillTx)pillTx.textContent=bridgeConnected?t('bridge_connected'):t('bridge_idle');
  if(trimBtn)trimBtn.disabled=!bridgeConnected;
  const cur=sample??(bridgeHistory.length?bridgeHistory[bridgeHistory.length-1]:null);
  const fpsColorClass=(v:number)=>v>=60?'fps-good':v>=35?'fps-mid':v>0?'fps-low':'';
  if(cur){
    const bmFps=$('bmFps');
    if(bmFps){bmFps.textContent=cur.fps>0?`${Math.round(cur.fps)}`:'-';bmFps.className=fpsColorClass(cur.fps)}
    setText('bmLow1',cur.fps_1pct_low>0?`${Math.round(cur.fps_1pct_low)}`:'-');
    setText('bmLow01',cur.fps_01pct_low>0?`${Math.round(cur.fps_01pct_low)}`:'-');
    setText('bmFrameMs',cur.avg_frame_ms>0?`${cur.avg_frame_ms.toFixed(1)} ms`:'-');
    setText('bmHeap',cur.heap_max_mb>0?`${cur.heap_used_mb}/${cur.heap_max_mb} MB`:`${cur.heap_used_mb} MB`);
    setText('bmAllocCpu',`${cur.gc_pause_ms_delta} ms · ${cur.jvm_cpu_pct.toFixed(0)}%`);
    if(gpuChip){
      if(cur.gl_renderer){gpuChip.hidden=false;gpuChip.textContent=cur.gl_renderer}
    }
  }else{
    const bmFps=$('bmFps');
    if(bmFps){bmFps.textContent='-';bmFps.className=''}
    setText('bmLow1','-');
    setText('bmLow01','-');
    setText('bmFrameMs','-');
    setText('bmHeap','-');
    setText('bmAllocCpu','-');
    if(gpuChip){gpuChip.hidden=true;gpuChip.textContent=''}
  }
  // Home FPS-only pill (always visible in meta strip) + Statusbar chip
  const statusChip=$('statusPerfChip');
  const homeDot=$('homeLiveDot');
  const hlFps=$('hlFps');
  if(bridgeConnected&&cur&&cur.fps>0){
    if(homeDot)homeDot.classList.remove('idle','summary');
    if(hlFps){hlFps.textContent=`${Math.round(cur.fps)}`;hlFps.className=fpsColorClass(cur.fps)}
    if(statusChip){
      statusChip.hidden=false;
      const lowPart=cur.fps_1pct_low>0?` · 1% ${Math.round(cur.fps_1pct_low)}`:'';
      const heapPart=cur.heap_max_mb>0?` · ${(cur.heap_used_mb/1024).toFixed(1)}/${(cur.heap_max_mb/1024).toFixed(1)} GB`:'';
      setText('statusPerfText',`${Math.round(cur.fps)} FPS${lowPart}${heapPart}`);
    }
  }else{
    if(homeDot){homeDot.classList.add('idle');homeDot.classList.remove('summary')}
    if(hlFps){hlFps.textContent='-';hlFps.className=''}
    if(statusChip)statusChip.hidden=true;
  }
  const perfPaneVisible=!document.hidden
    &&!!$('page-settings')?.classList.contains('active')
    &&!!document.querySelector('.set-pane[data-pane="perf"]')?.classList.contains('active');
  if(perfPaneVisible){
    const line=$('bridgeSparkLine');
    const area=$('bridgeSparkArea');
    const idle=$('bridgeSparkIdle');
    const pts=bridgeHistory.slice(-80);
    if(line&&area){
      if(pts.length>=2){
        if(idle)idle.hidden=true;
        const maxFps=Math.max(60,...pts.map(p=>p.fps));
        const coords=pts.map((p,i)=>{
          const x=(i/(pts.length-1))*640;
          const y=78-Math.min(1,Math.max(0,p.fps/maxFps))*70;
          return `${x.toFixed(1)},${y.toFixed(1)}`;
        }).join(' ');
        line.setAttribute('points',coords);
        area.setAttribute('points',`0,84 ${coords} 640,84`);
      }else{
        if(idle)idle.hidden=false;
        line.setAttribute('points','');
        area.setAttribute('points','');
      }
    }
  }
  const sumBox=$('bridgeSummaryBox');
  if(sumBox){
    if(bridgeLastSummary){
      sumBox.hidden=false;
      const s=bridgeLastSummary;
      setText('bridgeSumMeta',`${s.mc_version} · ${s.duration_secs}s`);
      const body=`FPS ${s.avg_fps.toFixed(0)} · ${t('bridge_m_low1')} ${s.avg_1pct_low.toFixed(0)} · ${t('bridge_m_low01')} ${s.avg_01pct_low.toFixed(0)} · ${t('bridge_m_heap')} ${s.peak_heap_mb}/${s.heap_max_mb} MB · ${t('bridge_m_gc')} ${s.total_gc_pause_ms} ms (${s.total_gc_count}×)${s.gl_renderer?` · ${s.gl_renderer}`:''}`;
      setText('bridgeSumBody',body);
    }else{
      sumBox.hidden=true;
    }
  }
}

async function refreshBridgeStatus(){
  if(!hasTauri)return;
  try{
    const st=await invoke<BridgeStatus>('get_bridge_status');
    bridgeConnected=st.connected;
    bridgeHistory=st.history||[];
    bridgeLastSummary=st.last_summary||null;
    renderBridgeLive(st.latest);
  }catch{/* ignore */}
}

$('bridgeEnabledToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.bridge_enabled=settings.bridge_enabled===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('bridgeTelToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.bridge_telemetry=settings.bridge_telemetry===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('bridgeUiToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.bridge_ingame_ui=settings.bridge_ingame_ui===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('bridgeHotSkinToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.bridge_hot_skin=settings.bridge_hot_skin===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('bridgeHdSkinToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.bridge_hd_skins=settings.bridge_hd_skins===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
const toggleSkinSync=()=>{
  if(!settings)return;
  settings.skin_p2p_sync=settings.skin_p2p_sync===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
};
$('bridgeSkinSyncToggle')?.addEventListener('click',toggleSkinSync);
$('wardP2pSyncToggle')?.addEventListener('click',toggleSkinSync);
$('bridgeAutoGcToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.bridge_auto_gc=settings.bridge_auto_gc===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('bridgeIntervalSeg')?.addEventListener('click',(e)=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('.seg-btn');
  if(!b||!settings)return;
  settings.bridge_interval_ms=Number(b.dataset.biv)||1000;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('bridgeTrimRamBtn')?.addEventListener('click',async()=>{
  if(!hasTauri||!bridgeConnected)return;
  try{
    await invoke('bridge_trigger_gc');
    toast(t('bridge_trim_sent'));
  }catch(err){toast(String(err),true)}
});
const openPerfTab=()=>{
  document.querySelector<HTMLButtonElement>('#nav button[data-page="settings"]')?.click();
  const tab=document.querySelector<HTMLButtonElement>('#setNav button[data-sec="perf"]');
  tab?.click();
};
$('homeLivePerf')?.addEventListener('click',openPerfTab);
$('statusPerfChip')?.addEventListener('click',openPerfTab);

$('perfFpsAutoBtn')?.addEventListener('click',async()=>{
  mcOpts.max_fps=260;
  renderMcOptions();
  await saveMcOptionsNow();
  toast(tf('perf_fps_auto_toast',{val:`${t('set_auto')} (∞)`}));
});

function setPerfView(mode:'simple'|'advanced'){
  const pane=$('perfPane');
  if(pane)pane.dataset.perfView=mode;
  document.querySelectorAll<HTMLButtonElement>('#perfViewSeg .seg-btn').forEach(b=>b.classList.toggle('active',b.dataset.pview===mode));
  try{localStorage.setItem('rime.perfView',mode)}catch{/* ignore */}
}
setPerfView(localStorage.getItem('rime.perfView')==='advanced'?'advanced':'simple');
$('perfViewSeg')?.addEventListener('click',(e)=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('.seg-btn');
  if(!b)return;
  setPerfView(b.dataset.pview==='advanced'?'advanced':'simple');
});
$('perfOpenAdvBtn')?.addEventListener('click',()=>setPerfView('advanced'));

async function savePerfSettingsAndRefresh(){
  if(!settings)return;
  if(hasTauri){
    await invoke('set_settings',{newSettings:settings}).catch(err=>toast(String(err),true));
    await refreshPerfPreview();
  }else{
    renderSettings();
  }
}

$('perfMasterToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  const anyOn=settings.perf_jvm!==false||settings.perf_gpu_env!==false||settings.perf_priority!==false||settings.perf_mc_options!==false;
  const next=!anyOn;
  settings.perf_jvm=next;
  settings.perf_gpu_env=next;
  settings.perf_priority=next;
  settings.perf_mc_options=next;
  if(next)settings.perf_mc_options_applied=false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfUltraToggle')?.addEventListener('click',()=>{
  void toggleUltraPerformance(!settings?.perf_ultra);
});
$('perfUltraRevertBtn')?.addEventListener('click',()=>{
  void toggleUltraPerformance(false);
});
$('perfJvmToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.perf_jvm=settings.perf_jvm===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfGpuToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  const curOn=settings.perf_gpu_env!==false&&settings.perf_glthread!==false;
  settings.perf_gpu_env=!curOn;
  settings.perf_glthread=!curOn;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfPresetGrid')?.addEventListener('click',async(e)=>{
  const card=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-ppreset]');
  if(!card||!settings)return;
  const mode=card.dataset.ppreset;
  if(settings.perf_ultra){
    await toggleUltraPerformance(false);
  }
  settings.perf_jvm=true;
  settings.perf_gpu_env=true;
  settings.perf_priority=true;
  settings.perf_mc_options=true;
  settings.perf_glthread=true;
  if(mode==='lowram'){
    settings.perf_gc_mode='g1';
    settings.perf_gc_pause_ms=35;
    settings.perf_xms_mode='quarter';
    settings.perf_str_dedup=true;
    settings.perf_compact_headers=true;
    settings.perf_on_launch='minimize';
    mcOpts.simulation_distance=5;
    mcOpts.prioritize_chunk_updates=1;
    mcOpts.entity_distance_scaling=0.5;
    mcOpts.biome_blend_radius=1;
    mcOpts.cloud_range=16;
    renderMcOptions();
    saveMcOptionsNow();
  }else if(mode==='zgc'){
    settings.perf_gc_mode='zgc';
    settings.perf_xms_mode='half';
    settings.perf_str_dedup=true;
    settings.perf_compact_headers=true;
    settings.perf_on_launch='keep';
    mcOpts.prioritize_chunk_updates=1;
    renderMcOptions();
    saveMcOptionsNow();
  }else{
    settings.ram_auto=true;
    settings.perf_gc_mode='g1';
    settings.perf_gc_pause_ms=50;
    settings.perf_xms_mode='auto';
    settings.perf_str_dedup=true;
    settings.perf_compact_headers=true;
    settings.perf_shader_cache_gb=4;
    settings.perf_prime_mode='auto';
    settings.perf_on_launch='keep';
    settings.perf_mc_options_applied=false;
  }
  renderSettings();
  await savePerfSettingsAndRefresh();
});
$('perfRamRange')?.addEventListener('input',e=>{
  if(!settings)return;
  settings.ram_gb=parseFloat((e.target as HTMLInputElement).value);
  settings.ram_auto=false;
  renderSettings();
});
$('perfRamRange')?.addEventListener('change',()=>void savePerfSettingsAndRefresh());
$('perfRamAutoBtn')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.ram_auto=true;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfGcSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-gc]');
  if(!b||!settings)return;
  settings.perf_gc_mode=b.dataset.gc||'g1';
  settings.perf_jvm=true;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfGcPauseRange')?.addEventListener('input',e=>{
  if(!settings)return;
  settings.perf_gc_pause_ms=Number((e.target as HTMLInputElement).value)||50;
  renderSettings();
});
$('perfGcPauseRange')?.addEventListener('change',()=>void savePerfSettingsAndRefresh());
$('perfXmsSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-xms]');
  if(!b||!settings)return;
  settings.perf_xms_mode=b.dataset.xms||'auto';
  settings.perf_jvm=true;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfStrDedupToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.perf_str_dedup=settings.perf_str_dedup===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfCompactHdrToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.perf_compact_headers=settings.perf_compact_headers===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfOnLaunchSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-onlaunch]');
  if(!b||!settings)return;
  settings.perf_on_launch=b.dataset.onlaunch||'keep';
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfCacheSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-scache]');
  if(!b||!settings)return;
  settings.perf_shader_cache_gb=Number(b.dataset.scache)||4;
  settings.perf_gpu_env=true;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfPrimeSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-prime]');
  if(!b||!settings)return;
  settings.perf_prime_mode=b.dataset.prime||'auto';
  renderSettings();
  void savePerfSettingsAndRefresh();
});

/* In-game CPU & Graphics options.txt controls on Performance page */
$('perfChunkSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-chunk]');
  if(!b)return;
  mcOpts.prioritize_chunk_updates=Number(b.dataset.chunk)||0;
  renderMcOptions();saveMcOptionsNow();
});
$('perfSimRange')?.addEventListener('input',e=>{mcOpts.simulation_distance=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('perfSimRange')?.addEventListener('change',saveMcOptionsNow);
$('perfEntityRange')?.addEventListener('input',e=>{mcOpts.entity_distance_scaling=Number((e.target as HTMLInputElement).value)/100;renderMcOptions()});
$('perfEntityRange')?.addEventListener('change',saveMcOptionsNow);
$('perfBiomeRange')?.addEventListener('input',e=>{mcOpts.biome_blend_radius=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('perfBiomeRange')?.addEventListener('change',saveMcOptionsNow);
$('perfCloudRange')?.addEventListener('input',e=>{mcOpts.cloud_range=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('perfCloudRange')?.addEventListener('change',saveMcOptionsNow);

$('perfRenderRange')?.addEventListener('input',e=>{mcOpts.render_distance=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('perfRenderRange')?.addEventListener('change',saveMcOptionsNow);
$('perfFpsRange')?.addEventListener('input',e=>{mcOpts.max_fps=Number((e.target as HTMLInputElement).value);renderMcOptions()});
$('perfFpsRange')?.addEventListener('change',saveMcOptionsNow);
$('perfGfxSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-pgfx]');
  if(!b)return;
  mcOpts.graphics_mode=Number(b.dataset.pgfx)||0;
  renderMcOptions();saveMcOptionsNow();
});
$('perfPartSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-ppart]');
  if(!b)return;
  mcOpts.particles=Number(b.dataset.ppart)||0;
  renderMcOptions();saveMcOptionsNow();
});
$('perfMipmapSeg')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-pmip]');
  if(!b)return;
  mcOpts.mipmap_levels=Number(b.dataset.pmip)||0;
  renderMcOptions();saveMcOptionsNow();
});
$('perfVsyncToggle')?.addEventListener('click',()=>{mcOpts.enable_vsync=mcOpts.enable_vsync===false;renderMcOptions();saveMcOptionsNow()});
$('perfAoToggle')?.addEventListener('click',()=>{mcOpts.ambient_occlusion=mcOpts.ambient_occlusion===false;renderMcOptions();saveMcOptionsNow()});
$('perfShadowsToggle')?.addEventListener('click',()=>{mcOpts.entity_shadows=mcOpts.entity_shadows===false;renderMcOptions();saveMcOptionsNow()});
$('perfCloudsToggle')?.addEventListener('click',()=>{mcOpts.render_clouds=mcOpts.render_clouds===false;renderMcOptions();saveMcOptionsNow()});
$('perfPrioToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.perf_priority=settings.perf_priority===false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfMcOptsToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  const next=settings.perf_mc_options===false;
  settings.perf_mc_options=next;
  if(next)settings.perf_mc_options_applied=false;
  renderSettings();
  void savePerfSettingsAndRefresh();
});
$('perfWinGpuToggle')?.addEventListener('click',async()=>{
  if(!settings)return;
  const next=!settings.perf_win_gpu_pref;
  settings.perf_win_gpu_pref=next;
  renderSettings();
  await savePerfSettingsAndRefresh();
  if(hasTauri){
    try{
      if(next)await invoke('win_gpu_pref_apply',{});
      else await invoke('win_gpu_pref_reset');
    }catch(err){
      toast(String(err),true);
    }
  }
});
$('hwAccelToggle')?.addEventListener('click',async()=>{
  if(!settings)return;
  settings.hw_accel=!settings.hw_accel;
  renderSettings();
  await savePerfSettingsAndRefresh();
  toast(t('perf_restart_required'));
});
$('perfResetAutoBtn')?.addEventListener('click',async()=>{
  if(!settings)return;
  if(settings.perf_ultra){
    await toggleUltraPerformance(false);
  }
  const hadWinGpu=!!settings.perf_win_gpu_pref;
  settings.ram_auto=true;
  settings.perf_jvm=true;
  settings.perf_gpu_env=true;
  settings.perf_priority=true;
  settings.perf_mc_options=true;
  settings.perf_mc_options_applied=false;
  settings.perf_win_gpu_pref=false;
  settings.perf_gc_mode='g1';
  settings.perf_gc_pause_ms=50;
  settings.perf_xms_mode='auto';
  settings.perf_str_dedup=true;
  settings.perf_compact_headers=true;
  settings.perf_shader_cache_gb=4;
  settings.perf_glthread=true;
  settings.perf_prime_mode='auto';
  settings.perf_on_launch='keep';
  await savePerfSettingsAndRefresh();
  if(hasTauri&&hadWinGpu){
    await invoke('win_gpu_pref_reset').catch(err=>toast(String(err),true));
  }
});
$('perfCopyFlags')?.addEventListener('click',()=>{
  const text=$('perfFlagsCode')?.textContent||'';
  navigator.clipboard?.writeText(text).then(()=>toast(t('log_copied'))).catch(()=>toast(t('srv_copy_fail'),true));
});
$('perfCopyEnv')?.addEventListener('click',()=>{
  const text=$('perfEnvCode')?.textContent||'';
  navigator.clipboard?.writeText(text).then(()=>toast(t('log_copied'))).catch(()=>toast(t('srv_copy_fail'),true));
});

$('ramRange')?.addEventListener('input',e=>{if(!settings)return;settings.ram_gb=parseFloat((e.target as HTMLInputElement).value);settings.ram_auto=false;renderSettings()});
$('ramRange')?.addEventListener('change',()=>{void savePerfSettingsAndRefresh()});
$('fsToggle')?.addEventListener('click',()=>{if(!settings)return;settings.fullscreen=!settings.fullscreen;renderSettings();saveSettingsNow()});
$('discordRpcToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.discord_rpc=settings.discord_rpc===false;
  renderSettings();
  saveSettingsNow();
  toast(settings.discord_rpc?t('set_discord_on'):t('set_discord_off'));
});
$('isolateToggle')?.addEventListener('click',()=>{
  if(!settings)return;
  settings.isolate_profiles=!settings.isolate_profiles;
  renderSettings();
  void invoke('set_settings',{newSettings:settings}).then(async()=>{
    libEpoch++;
    await refreshSystemInfo();
    void loadMcOptions();
    LIB_TYPES.forEach(t=>{libFiles[t]=undefined;libMeta[t]=undefined;libMissing[t]=undefined;void refreshLib(t,true)});
    toast(settings?.isolate_profiles?t('set_iso_on'):t('set_iso_off'));
  }).catch(err=>toast(String(err),true));
});
const onResChange=()=>{
  if(!settings)return;
  const w=parseInt($<HTMLInputElement>('resWidth')?.value||'',10);
  const h=parseInt($<HTMLInputElement>('resHeight')?.value||'',10);
  settings.resolution=w>=320&&h>=240?[w,h]:null;
  saveSettingsNow();
};
$('resWidth')?.addEventListener('change',onResChange);
$('resHeight')?.addEventListener('change',onResChange);
document.querySelectorAll<HTMLButtonElement>('.num-step-btn').forEach(btn=>{
  btn.addEventListener('click',()=>{
    const id=btn.dataset.stepTarget||'';
    const delta=Number(btn.dataset.stepDelta||0);
    const inp=$<HTMLInputElement>(id);
    if(!inp||!delta)return;
    const min=Number(inp.min||0);
    const max=Number(inp.max||99999);
    const fallback=id==='resWidth'?1280:720;
    const cur=parseInt(inp.value,10);
    const base=Number.isFinite(cur)?cur:fallback;
    const next=Math.max(min,Math.min(max,base+delta));
    inp.value=String(next);
    // Keep companion field populated with sensible default if empty
    const otherId=id==='resWidth'?'resHeight':'resWidth';
    const other=$<HTMLInputElement>(otherId);
    if(other&&!other.value.trim()){
      other.value=otherId==='resWidth'?'1280':'720';
    }
    onResChange();
  });
});
$('jvmArgsInput')?.addEventListener('change',()=>{if(!settings)return;settings.jvm_args=($<HTMLInputElement>('jvmArgsInput').value||'').trim();saveSettingsNow()});
$('jvmPresetG1')?.addEventListener('click',()=>{if(!settings)return;settings.jvm_args=G1GC_PRESET;renderSettings();saveSettingsNow();toast(t('set_g1_applied'))});
$('jvmPresetClear')?.addEventListener('click',()=>{if(!settings)return;settings.jvm_args='';renderSettings();saveSettingsNow();toast(t('set_flags_cleared'))});
$('javaPathInput')?.addEventListener('change',()=>{if(!settings)return;settings.java_path=($<HTMLInputElement>('javaPathInput').value||'').trim();saveSettingsNow()});
$('javaPickBtn')?.addEventListener('click',()=>{
  void invoke<string|null>('pick_java_file').then(p=>{
    if(!p||!settings)return;
    settings.java_path=p;renderSettings();saveSettingsNow();toast(t('set_java_custom'));
  }).catch(err=>toast(String(err),true));
});
$('javaClearBtn')?.addEventListener('click',()=>{if(!settings)return;settings.java_path='';renderSettings();saveSettingsNow();toast(t('set_java_auto_toast'))});

/* ================= GAME LOG / CRASH VIEWER ================= */
let lastLogPath='';
let lastLogProfileId:string|undefined;
let lastLogRaw='';
let logFilter:'all'|'err'|'warn'='all';
let logQuery='';
let currentDiag:CrashDiagnosis|null=null;

function classifyLogLine(line:string):'err'|'warn'|'info'{
  if(line.includes('/ERROR]')||line.includes('/FATAL]')||line.includes('Exception')||line.includes('Error:')||line.includes('Caused by:'))return 'err';
  if(line.includes('/WARN]'))return 'warn';
  return 'info';
}

function renderLogLines(){
  const box=$('logContent');
  if(!box)return;
  if(!lastLogRaw){
    box.innerHTML=`<div class="log-empty-msg">${esc(t('log_empty'))}</div>`;
    return;
  }
  const q=logQuery.trim().toLowerCase();
  const lines=lastLogRaw.split('\n');
  const out:string[]=[];
  for(let i=0;i<lines.length;i++){
    const line=lines[i];
    const lvl=classifyLogLine(line);
    if(logFilter==='err'&&lvl!=='err')continue;
    if(logFilter==='warn'&&lvl!=='warn')continue;
    if(q&&!line.toLowerCase().includes(q))continue;
    out.push(`<div class="log-ln ${lvl}"><span class="log-ln-n">${i+1}</span><span class="log-ln-t">${esc(line)}</span></div>`);
  }
  box.innerHTML=out.length?out.join(''):`<div class="log-empty-msg">${esc(t('log_no_match'))}</div>`;
  box.scrollTop=box.scrollHeight;
}

function renderCrashDiag(d:CrashDiagnosis|null){
  const el=$('logDiag');
  currentDiag=d;
  if(!el)return;
  if(!d){el.hidden=true;el.innerHTML='';return}
  el.hidden=false;
  el.className=`crash-card ${d.severity}`;
  const ico=d.severity==='ok'?icon('checkMini',14):icon('warning',14);
  const actionBtn=d.action_id&&d.action_label
    ?`<button type="button" class="btn-primary btn-sm" data-crash-act="${esc(d.action_id)}">${esc(d.action_label)}</button>`
    :'';
  const evHtml=d.evidence?.length
    ?`<div class="crash-ev">${d.evidence.map(l=>`<div>${esc(l)}</div>`).join('')}</div>`
    :'';
  el.innerHTML=`<div class="crash-top">
    <div class="crash-title-wrap">
      <div class="crash-title">${ico}<span>${esc(d.title)}</span></div>
      <div class="crash-summary">${esc(d.summary)}</div>
      ${d.fix?`<div class="crash-fix">${esc(d.fix)}</div>`:''}
    </div>
    ${actionBtn}
  </div>${evHtml}`;
}

async function openGameLog(profileId?:string,title?:string){
  lastLogProfileId=profileId;
  logFilter='all';
  logQuery='';
  const si=$<HTMLInputElement>('logSearch');if(si)si.value='';
  document.querySelectorAll<HTMLButtonElement>('#logFilterPills button').forEach(b=>b.classList.toggle('on',b.dataset.lfilt==='all'));
  setText('logTitle',title||t('log_title'));
  setText('logPath',t('log_reading'));
  if($('logCounters'))$('logCounters').innerHTML='';
  renderCrashDiag(null);
  lastLogRaw='';
  if($('logContent'))$('logContent').innerHTML=`<div class="log-empty-msg">${esc(t('log_reading'))}</div>`;
  $('logOverlay')?.classList.add('open');
  try{
    const res=await invoke<LogResponse>('read_game_log',{profileId:profileId??null,maxLines:400});
    lastLogPath=res.path||'';
    setText('logPath',res.display_path||res.path||'-');
    if(res.exists){
      lastLogRaw=res.content||'';
      const c=$('logCounters');
      if(c){
        const errs=res.error_count||0,warns=res.warn_count||0,total=res.total_lines||0;
        c.innerHTML=`<span class="log-stat">${esc(tf('log_lines',{count:total}))}</span>${errs?`<span class="log-stat err">${errs} ${esc(t('log_err'))}</span>`:''}${warns?`<span class="log-stat warn">${warns} ${esc(t('log_warn'))}</span>`:''}`;
      }
      renderCrashDiag(res.diagnosis||null);
      renderLogLines();
    }else{
      lastLogRaw='';
      if($('logContent'))$('logContent').innerHTML=`<div class="log-empty-msg">${esc(t('log_none_yet'))}</div>`;
    }
  }catch(e){
    lastLogPath='';
    setText('logPath','-');
    lastLogRaw=String(e);
    renderLogLines();
  }
}
function closeGameLog(){$('logOverlay')?.classList.remove('open')}
$('logClose')?.addEventListener('click',closeGameLog);
$('logOverlay')?.addEventListener('click',e=>{if(e.target===$('logOverlay'))closeGameLog()});
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&$('logOverlay')?.classList.contains('open'))closeGameLog()});
$('logFilterPills')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-lfilt]');
  if(!b)return;
  logFilter=(b.dataset.lfilt as 'all'|'err'|'warn')||'all';
  document.querySelectorAll<HTMLButtonElement>('#logFilterPills button').forEach(x=>x.classList.toggle('on',x===b));
  renderLogLines();
});
$('logSearch')?.addEventListener('input',e=>{logQuery=(e.target as HTMLInputElement).value||'';renderLogLines()});
$('logDiag')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-crash-act]');
  if(!b)return;
  const act=b.dataset.crashAct;
  if(act==='increase_ram'&&settings){
    const curGb=settings.ram_auto!==false&&perfPreview?perfPreview.heap_mb/1024:(settings.ram_gb||2);
    const next=Math.min(sysInfo.max_ram_gb,Math.max(2,Math.ceil(curGb+2)));
    settings.ram_gb=next;
    settings.ram_auto=false;
    renderSettings();renderHero();
    void savePerfSettingsAndRefresh();
    toast(tf('set_ram_updated',{gb:next}));
  }else if(act==='auto_java'&&settings){
    settings.java_path='';
    renderSettings();saveSettingsNow();
    toast(t('set_java_auto_toast'));
  }else if(act==='dedupe_mods'){
    void invoke<number>('dedupe_mods',{ptype:'mod'}).then(n=>{
      libFiles.mod=undefined;libMeta.mod=undefined;libMissing.mod=undefined;
      toast(n?tf('lib_dupes_moved',{count:n}):t('lib_no_dupes'));
      void refreshLib('mod',true);
    }).catch(err=>toast(String(err),true));
  }else if(act==='open_mods'){
    closeGameLog();
    goPage('library');
    setLibTab('mods');
  }
});
$('logRefresh')?.addEventListener('click',()=>void openGameLog(lastLogProfileId,$('logTitle')?.textContent||t('log_title')));
$('logCopy')?.addEventListener('click',()=>{
  const head=currentDiag?`[Crash Diagnosis] ${currentDiag.title}\n${currentDiag.summary}\n${currentDiag.fix}\n\n`:'';
  void navigator.clipboard?.writeText(head+(lastLogRaw||'')).then(()=>toast(t('log_copied'))).catch(()=>toast(t('srv_copy_fail'),true));
});
$('logOpenFile')?.addEventListener('click',()=>{if(!lastLogPath){toast(t('log_no_file'),true);return}void invoke('open_log_file',{path:lastLogPath}).catch(e=>toast(String(e),true))});
$('statusLogBtn')?.addEventListener('click',()=>void openGameLog(selectedCombo()?.id||activeProfile()?.id));
$('openLogBtn')?.addEventListener('click',()=>void openGameLog(selectedCombo()?.id||activeProfile()?.id));

const handleExtNoteLink=(e:MouseEvent)=>{
  const a=(e.target as HTMLElement).closest<HTMLAnchorElement>('a[data-ext-url]');
  if(!a)return;
  e.preventDefault();
  if(e.type==='click'||e.button===1){
    const url=a.dataset.extUrl||'';
    if(url)void invoke('open_url',{url}).catch(err=>toast(String(err),true));
  }
};
$('catDetBody')?.addEventListener('click',handleExtNoteLink);
$('catDetBody')?.addEventListener('auxclick',handleExtNoteLink);

/* ================= APPEARANCE ================= */
let theme:ThemeState=initTheme();

/* Không còn webview zoom / auto-scale - UI luôn ở kích thước tự nhiên 100%.
   Chỉ cập nhật readout kích thước/tỉ lệ cửa sổ cho thông tin. */
function syncScale(){
  setText('roSize',scaleReadout().size);
  setText('roAspect',scaleReadout().aspect);
  setText('roScale','100%');
}

function markSeg(id:string,attr:string,value:string){
  document.querySelectorAll<HTMLButtonElement>(`#${id} .seg-btn`).forEach(b=>{
    const on=b.dataset[attr]===value;
    b.classList.toggle('active',on);
    b.setAttribute('aria-selected',String(on));
  });
}

function renderAppearance(){
  /* surface theme */
  document.querySelectorAll<HTMLButtonElement>('#modePick .st-mode-tile').forEach(b=>{
    const on=b.dataset.mode===theme.mode;
    b.classList.toggle('active',on);
    b.setAttribute('aria-pressed',String(on));
  });

  /* accent */
  const setSlider=(id:string,v:number)=>{const el=$<HTMLInputElement>(id);if(el)el.value=String(Math.round(v))};
  setSlider('hueRange',theme.hue); setSlider('satRange',theme.sat); setSlider('lightRange',theme.light);
  setSlider('hue2Range',theme.hue2); setSlider('sat2Range',theme.sat2); setSlider('light2Range',theme.light2);
  setSlider('angleRange',theme.angle); setSlider('glassRange',theme.glass); setSlider('bgGlowRange',theme.bgGlow);
  setSlider('bgOpacityRange',theme.bgOpacity); setSlider('bgDimRange',theme.bgDim);
  setSlider('radiusRange',theme.radius); setSlider('borderRange',theme.border);
  setText('hueVal',`${Math.round(theme.hue)}°`); setText('satVal',`${Math.round(theme.sat)}%`); setText('lightVal',`${Math.round(theme.light)}%`);
  setText('hue2Val',`${Math.round(theme.hue2)}°`); setText('sat2Val',`${Math.round(theme.sat2)}%`); setText('light2Val',`${Math.round(theme.light2)}%`);
  setText('angleVal',`${Math.round(theme.angle)}°`);
  setText('glassVal',`${Math.round(theme.glass)}%`); setText('bgGlowVal',`${Math.round(theme.bgGlow)}%`);
  setText('bgOpacityVal',`${Math.round(theme.bgOpacity)}%`); setText('bgDimVal',`${Math.round(theme.bgDim)}%`);
  setText('radiusVal',`${Math.round(theme.radius)}px`); setText('borderVal',`${Math.round(theme.border)}%`);
  markSeg('sidebarStyleSeg','sstyle',theme.sidebar);
  $('wpMinimalBtn')?.classList.toggle('active',theme.wallpaper==='none');
  renderWallpaperGrid();

  const a=accentHex(theme), b=accent2Hex(theme);
  setText('accentHex',a.toUpperCase()); setText('c1Hex',a.toUpperCase());
  setText('c2Hex',b.toUpperCase());
  const chip=$('huePreview');
  if(chip){
    /* Preview pha màu thật - chuyển sắc mượt giữa 2 màu, không phải 2 nửa gắt */
    chip.style.background=theme.accentMode==='gradient'
      ? `linear-gradient(115deg, ${a} 0%, ${b} 100%)`
      : a;
    chip.style.boxShadow=`0 0 0 1px rgba(255,255,255,.2), 0 10px 28px -12px ${a}`;
  }
  const c1=$('c1Dot'),c2=$('c2Dot');
  if(c1)c1.style.background=a;
  if(c2)c2.style.background=b;
  const named=COLOR_PRESETS.find(p=>Math.abs(p.hue-theme.hue)<3&&Math.abs(p.light-theme.light)<5);
  setText('accentNote',`${named?named.name:'Custom mix'} · ${Math.round(theme.light)}% light`);
  $('c2Col')?.classList.toggle('muted',theme.accentMode!=='gradient');
  $('angleRange')?.toggleAttribute('disabled',theme.accentMode!=='gradient');
  $('angleWrap')?.classList.toggle('muted',theme.accentMode!=='gradient');

  markSeg('accentModeSeg','amode',theme.accentMode);
  markSeg('densitySeg','density',theme.density);

  /* swatches - built once, highlighted from current state */
  const grid=$('colorPresets');
  if(grid&&!grid.childElementCount){
    grid.innerHTML=COLOR_PRESETS.map((p,i)=>{
      const second=COLOR_PRESETS[(i+5)%COLOR_PRESETS.length];
      return `<button class="color-swatch" data-i="${i}" title="${p.name} + ${second.name} (Shift: only second)" aria-label="${p.name}"><i style="background:hsl(${p.hue} ${p.sat}% ${p.light}%)"></i><span>${p.name}</span></button>`;
    }).join('');
  }
  grid?.querySelectorAll<HTMLElement>('.color-swatch').forEach(el=>{
    const p=COLOR_PRESETS[Number(el.dataset.i)];
    el.classList.toggle('sel',!!p&&Math.abs(p.hue-theme.hue)<3&&Math.abs(p.light-theme.light)<5);
  });

  const mt=$('motionToggle');
  if(mt){mt.classList.toggle('on',theme.motion);mt.setAttribute('aria-checked',String(theme.motion))}
  syncScale();
}

function setTheme(next:Partial<ThemeState>,animate=false){
  theme={...theme,...next};
  applyTheme(theme,animate);
  saveThemeDebounced();
  renderAppearance();
}

/* debounce localStorage - không ghi mỗi pixel kéo (sync I/O gây lag) */
let saveTimer=0;
function saveThemeDebounced(){
  window.clearTimeout(saveTimer);
  saveTimer=window.setTimeout(()=>saveTheme(theme),250);
}
function saveThemeNow(){
  window.clearTimeout(saveTimer);
  saveTheme(theme);
}

/* ---- segmented controls ---- */
function bindSeg(id:string,attr:string,apply:(v:string)=>void){
  $(id)?.addEventListener('click',e=>{
    const b=(e.target as HTMLElement).closest<HTMLButtonElement>(`button[data-${attr}]`);
    if(!b)return;
    apply(b.dataset[attr]||'');
  });
}
bindSeg('modePick','mode',v=>setTheme({mode:v==='sea'?'sea':'dark'},true));
bindSeg('accentModeSeg','amode',v=>setTheme({accentMode:v==='solid'?'solid':'gradient'},true));
bindSeg('densitySeg','density',v=>setTheme({density:v==='compact'?'compact':'comfy'},true));
bindSeg('sidebarStyleSeg','sstyle',v=>setTheme({sidebar:(v==='tint'||v==='solid'?v:'glass') as SidebarStyle},true));

/* ================= LANGUAGE PICKER (11 locales + vector flags) ================= */
function renderLangPicker(lang:Lang){
  const cur=localeInfo(lang);
  const btnCur=$('langBtnCur');
  if(btnCur)btnCur.innerHTML=`${flagSvg(cur.code,20,14)}<span>${esc(cur.name)}</span><small>${esc(cur.tag)}</small>`;
  const list=$('langList');
  if(list){
    list.innerHTML=LOCALES.map(l=>{
      const on=l.code===lang;
      return `<button class="lang-opt${on?' sel':''}" data-lang="${l.code}" aria-selected="${on}"><span class="lang-opt-main">${flagSvg(l.code,22,15)}<span class="lang-opt-tx"><b>${esc(l.name)}</b><small>${esc(l.region)}</small></span></span>${on?`<span class="dd-check">${icon('checkMini',13)}</span>`:''}</button>`;
    }).join('');
  }
  const splashCur=$('splashLangCur');
  if(splashCur)splashCur.innerHTML=`${flagSvg(cur.code,16,11)}<span>${esc(cur.name)}</span>`;
  const slist=$('splashLangList');
  if(slist){
    slist.innerHTML=LOCALES.map(l=>{
      const on=l.code===lang;
      return `<button class="lang-opt${on?' sel':''}" data-lang="${l.code}" aria-selected="${on}"><span class="lang-opt-main">${flagSvg(l.code,20,14)}<span class="lang-opt-tx"><b>${esc(l.name)}</b><small>${esc(l.region)}</small></span></span>${on?`<span class="dd-check">${icon('checkMini',12)}</span>`:''}</button>`;
    }).join('');
  }
}
function selectLanguage(raw:string,save=true){
  const lang=normalizeLang(raw);
  applyI18n(lang);
  renderLangPicker(lang);
  renderHero();
  renderQVers();
  renderVers();
  renderAccount();
  void renderAccList();
  renderSystemInfo();
  renderSettings();
  renderMcOptions();
  renderBridgeLive();
  setSrvSort(srvSort);
  paintLib();
  paintCatalog();
  renderWardrobeCatalog();
  renderWallpaperGrid();
  const discSortKey = discSort === 'downloads' ? 'disc_sort_dl' : discSort === 'updated' ? 'disc_sort_upd' : discSort === 'newest' ? 'disc_sort_new' : 'disc_sort_rel';
  setText('discSortLabel', t(discSortKey));
  const libSortKey = libSortMode === 'mcver' ? 'lib_sort_ver' : libSortMode === 'size' ? 'lib_sort_size' : libSortMode === 'recent' ? 'lib_sort_recent' : libSortMode === 'loader' ? 'lib_loader' : 'srv_sort_name';
  setText('libSortLabel', t(libSortKey));
  if(!installingTarget&&!launchingBusy)setText('statusText',running?t('hint_running'):t('status_ready'));
  if(save&&settings){settings.language=lang;saveSettingsNow()}
}
const langDd=$('langDd');
function closeLangMenu(){langDd?.classList.remove('open');$('langMenu')?.classList.remove('open');$('langBtn')?.setAttribute('aria-expanded','false')}
$('langBtn')?.addEventListener('click',e=>{
  e.stopPropagation();
  const open=!$('langMenu')?.classList.contains('open');
  langDd?.classList.toggle('open',open);
  $('langMenu')?.classList.toggle('open',open);
  $('langBtn')?.setAttribute('aria-expanded',String(open));
});
$('langList')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-lang]');
  if(!b)return;
  selectLanguage(b.dataset.lang||'en-US',true);
  closeLangMenu();
});
document.addEventListener('click',e=>{if(!langDd?.contains(e.target as Node))closeLangMenu()});

/* ================= STANDALONE SPLASH BOOTSTRAPPER (540x348 pre-launch installer) ================= */
let setupEnv:EnvCheck|null=null;
let setupJavaBusy=false;
let setupFirstRun=false;
let splashRunId=0;

function setSplash(pct:number,statusTx:string,metricsTx?:string,err=false,hintTx=''){
  const clamped=Math.max(0,Math.min(100,Math.round(pct)));
  const fill=$('splashFill');
  if(fill)fill.style.width=`${clamped}%`;
  setText('splashPct',`${clamped}%`);
  if(statusTx)setText('splashStatus',statusTx);
  if(metricsTx!==undefined)setText('splashMetrics',metricsTx);
  setText('splashHint',hintTx);
  $('splashDot')?.classList.toggle('err',err);
  const errBox=$('splashErrActs');
  const hint=$('splashHint');
  if(errBox)errBox.hidden=!err;
  if(hint)hint.hidden=err;
}

const pause=(ms:number)=>new Promise<void>(r=>window.setTimeout(r,ms));

async function runSplashBootstrap(){
  const runId=++splashRunId;
  setupJavaBusy=false;
  setSplash(8,t('splash_checking'),'-',false,'');
  try{
    if(hasTauri){
      setupEnv=await invoke<EnvCheck>('check_environment');
      if(runId!==splashRunId)return;
      const ramInfo=`${setupEnv.total_ram_gb} GB RAM · ${setupEnv.recommended_ram_gb} GB -Xmx`;
      setSplash(20,t('splash_checking'),ramInfo,false,'');
      await pause(180);
      if(runId!==splashRunId)return;

      if(!setupEnv.java21_ready){
        setupJavaBusy=true;
        setSplash(24,t('splash_java_dl'),'Java 21',false,'');
        await invoke<string>('install_essential_java',{major:21});
        setupJavaBusy=false;
        if(runId!==splashRunId)return;
      }else{
        setSplash(56,t('splash_java_verify'),'Java 21',false,'');
        await pause(240);
        if(runId!==splashRunId)return;
        setSplash(84,t('splash_java_verify'),`${ramInfo} · Java 21`,false,'');
        await pause(180);
        if(runId!==splashRunId)return;
      }

      setSplash(94,t('splash_manifest'),'',false,'');
      await Promise.race([refreshVersions(),pause(2800)]);
      if(runId!==splashRunId)return;
    }else{
      await pause(350);
      setSplash(68,t('splash_java_verify'),'Java 21',false,'');
      await pause(350);
    }

    setSplash(100,t('splash_ready'),'100%',false,'');
    await pause(220);
    if(runId!==splashRunId)return;
    await finishSetup();
  }catch(err){
    setupJavaBusy=false;
    if(runId!==splashRunId)return;
    setSplash(Math.max(12,Number(($('splashPct')?.textContent||'0').replace('%',''))||24),String(err),'Network / SHA-256',true,'');
  }
}

function openSetupWizard(requirePick=false){
  setupFirstRun=requirePick;
  $('appWindow')?.classList.toggle('setup-stage',requirePick);
  if(requirePick&&hasTauri)void invoke('set_setup_window_mode',{compact:true}).catch(()=>{});
  setText('splashVerPill',`v${sysInfo.version||'0.2.2-beta'}`);
  renderLangPicker(getLang());
  $('setupOverlay')?.classList.add('open');
  void runSplashBootstrap();
}

function closeSetupModal(){
  if(setupJavaBusy)return;
  if(setupFirstRun){
    void win?.close();
    return;
  }
  splashRunId++;
  $('setupOverlay')?.classList.remove('open');
}

async function finishSetup(){
  if(setupJavaBusy)return;
  if(settings){
    settings.setup_done=true;
    settings.language=getLang();
    if(setupFirstRun&&setupEnv){
      settings.ram_gb=setupEnv.recommended_ram_gb;
    }
    await invoke('set_settings',{newSettings:settings}).catch(()=>{});
    await refreshSystemInfo();
    renderSettings();
  }
  const wasFirstRun=setupFirstRun;
  setupFirstRun=false;
  $('appWindow')?.classList.remove('setup-stage');
  $('setupOverlay')?.classList.remove('open');
  if(wasFirstRun&&hasTauri)await invoke('set_setup_window_mode',{compact:false}).catch(()=>{});
}

const splashLangDd=$('splashLangDd');
function closeSplashLang(){splashLangDd?.classList.remove('open');$('splashLangMenu')?.classList.remove('open');$('splashLangBtn')?.setAttribute('aria-expanded','false')}
$('splashLangBtn')?.addEventListener('click',e=>{
  e.stopPropagation();
  const open=!$('splashLangMenu')?.classList.contains('open');
  splashLangDd?.classList.toggle('open',open);
  $('splashLangMenu')?.classList.toggle('open',open);
  $('splashLangBtn')?.setAttribute('aria-expanded',String(open));
});
$('splashLangList')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-lang]');
  if(!b)return;
  selectLanguage(b.dataset.lang||'en-US',true);
  closeSplashLang();
});
document.addEventListener('click',e=>{if(!splashLangDd?.contains(e.target as Node))closeSplashLang()});

$('splashMin')?.addEventListener('click',()=>void win?.minimize());
$('splashClose')?.addEventListener('click',closeSetupModal);
$('splashRetry')?.addEventListener('click',()=>{if(!setupJavaBusy)void runSplashBootstrap()});
$('splashSkip')?.addEventListener('click',()=>{if(!setupJavaBusy)void finishSetup()});
$('setupOverlay')?.addEventListener('click',e=>{if(e.target===$('setupOverlay')&&!setupFirstRun)closeSetupModal()});
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&$('setupOverlay')?.classList.contains('open')&&!setupFirstRun)closeSetupModal()});
$('openSetupBtn')?.addEventListener('click',()=>openSetupWizard(false));

/* ---- colour presets: mix a primary + a harmonious second colour ---- */
$('colorPresets')?.addEventListener('click',e=>{
  const el=(e.target as HTMLElement).closest<HTMLElement>('.color-swatch');
  if(!el)return;
  const i=Number(el.dataset.i||0);
  const p=COLOR_PRESETS[i], q=COLOR_PRESETS[(i+5)%COLOR_PRESETS.length];
  if(!p)return;
  if((e as MouseEvent).shiftKey)setTheme({hue2:q.hue,sat2:q.sat,light2:q.light,accentMode:'gradient'},true);
  else setTheme({hue:p.hue,sat:p.sat,light:p.light,hue2:q.hue,sat2:q.sat,light2:q.light},true);
});

/* ---- sliders: read the DOM inside rAF so a fast drag never applies a stale value ---- */
let sliderRaf=0;
function queueSliders(){
  if(sliderRaf)return;
  sliderRaf=requestAnimationFrame(()=>{
    sliderRaf=0;
    const n=(id:string,d:number)=>Number($<HTMLInputElement>(id)?.value||d);
    setTheme({
      hue:n('hueRange',theme.hue),sat:n('satRange',theme.sat),light:n('lightRange',theme.light),
      hue2:n('hue2Range',theme.hue2),sat2:n('sat2Range',theme.sat2),light2:n('light2Range',theme.light2),
      angle:n('angleRange',theme.angle),glass:n('glassRange',theme.glass),bgGlow:n('bgGlowRange',theme.bgGlow),
      bgOpacity:n('bgOpacityRange',theme.bgOpacity),bgDim:n('bgDimRange',theme.bgDim),
      radius:n('radiusRange',theme.radius),border:n('borderRange',theme.border),
    });
  });
}
['hueRange','satRange','lightRange','hue2Range','sat2Range','light2Range','angleRange','glassRange','bgGlowRange','bgOpacityRange','bgDimRange','radiusRange','borderRange']
  .forEach(id=>{
    $(id)?.addEventListener('input',()=>queueSliders());
    $(id)?.addEventListener('change',saveThemeNow);
  });

/* window resize → đọc lại size thật rồi auto scale; debounce để không giật */
let resizeTimer=0;
window.addEventListener('resize',()=>{
  window.clearTimeout(resizeTimer);
  resizeTimer=window.setTimeout(()=>{
    void refreshViewport().then(()=>syncScale());
  },160);
});
void refreshViewport().then(()=>syncScale());

$('motionToggle')?.addEventListener('click',()=>setTheme({motion:!theme.motion},true));

/* ---- reset ---- */
$('resetAppearance')?.addEventListener('click',()=>{
  theme={...DEFAULT_THEME};
  setCustomWallpaperUrl(null);
  applyTheme(theme,true);
  saveThemeNow();
  renderAppearance();
  toast(t('set_reset_done'));
});

$('openDirBtn')?.addEventListener('click',()=>void invoke('open_game_dir').catch(e=>toast(String(e),true)));
$('openDataBtn')?.addEventListener('click',()=>void invoke('open_data_dir').catch(e=>toast(String(e),true)));

function showConfirm(title:string,msg:string,yes:string,danger=false):Promise<boolean>{
  /* một dialog đang mở mà bị gọi lại → đóng cũ bằng false để promise cũ không
     treo vĩnh viễn (confirmedResolve chỉ lưu được một callback) */
  if(confirmResolve)confirmResolve(false);
  $('confirmTitle').textContent=title;$('confirmMsg').textContent=msg;$('confirmYes').textContent=yes;$('confirmYes').classList.toggle('danger',danger);$('confirmOverlay').classList.add('open');
  return new Promise(resolve=>confirmResolve=resolve)
}
function closeConfirm(v:boolean){$('confirmOverlay').classList.remove('open');confirmResolve?.(v);confirmResolve=null}
$('confirmYes')?.addEventListener('click',()=>closeConfirm(true));$('confirmNo')?.addEventListener('click',()=>closeConfirm(false));
$('confirmOverlay')?.addEventListener('click',e=>{if(e.target===$('confirmOverlay'))closeConfirm(false)});
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&$('confirmOverlay').classList.contains('open'))closeConfirm(false)});

/* Tauri events - guarded: a plain browser has no Tauri runtime, so listen()
   would reject and log 6 unhandled rejections instead of booting cleanly. */

/* Dừng animation nền khi cửa sổ ẩn/không focus - đỡ tốn GPU trên máy yếu */
function syncHidden(){
  const root=document.documentElement;
  const hidden=document.hidden||!document.hasFocus();
  root.dataset.hidden=hidden?'1':'0';
  const onWardrobe=document.getElementById('page-wardrobe')?.classList.contains('active');
  wardrobeViewer?.setActive(!!onWardrobe&&!document.hidden);
}
document.addEventListener('visibilitychange',syncHidden);
window.addEventListener('blur',syncHidden);
window.addEventListener('focus',syncHidden);
function listenSafe<P>(event:string,cb:(e:{payload:P})=>void){if(!hasTauri)return;void listen<P>(event,cb).catch(()=>{})}
interface ProgressPayload{stage:string;done:number;total:number;bytes_done?:number;bytes_total?:number;speed_bps?:number;msg:string}
listenSafe<ProgressPayload>('progress',e=>{
  const {stage,done,total,bytes_done,bytes_total,speed_bps,msg}=e.payload;
  if(stage==='done'){resetBar();$('statusText').textContent=running?t('hint_running'):t('status_ready');return}
  if(running&&!installingTarget&&!launchingBusy&&stage==='launch'){return}
  const rawPct=total>0?Math.min(100,Math.round((done/total)*100)):0;
  const spd=fmtSpeed(speed_bps);
  const bytePair=(bytes_done!==undefined&&bytes_total&&bytes_total>0)?`${fmtBytes(bytes_done)} / ${fmtBytes(bytes_total)}`:(bytes_done!==undefined&&bytes_done>0?fmtBytes(bytes_done):'');
  const eta=(bytes_done!==undefined&&bytes_total&&bytes_total>bytes_done)?fmtEta(bytes_total-bytes_done,speed_bps):'';
  const metrics=[bytePair,spd,eta].filter(Boolean).join(' · ');

  setBar(total<=0,rawPct,total>0?`${rawPct}%`:'');
  const stagePrefix=stage==='assets'?`Assets (${done.toLocaleString()}/${total.toLocaleString()})`:stage==='libraries'?`Libraries (${done}/${total})`:stage==='client'?'Client JAR':stage==='java'?t('set_java_t'):stage==='loader'?'Mod Loader':stage==='manifest'?'Manifest':'';
  $('statusText').textContent=[stagePrefix||msg,metrics].filter(Boolean).join(' · ')||msg||t('status_ready');

  if(installingTarget||launchingBusy){
    /* Map multi-stage Minecraft install into one smooth 2% -> 99% Hero bar */
    const weighted=stage==='manifest'?5
      :stage==='java'?Math.round(6+rawPct*0.16)
      :stage==='client'?Math.round(22+rawPct*0.16)
      :stage==='libraries'?Math.round(38+rawPct*0.22)
      :stage==='natives'?62
      :stage==='assets'?Math.round(62+rawPct*0.34)
      :stage==='loader'?Math.max(installPct,96)
      :Math.max(installPct,rawPct);
    installPct=Math.max(installPct,Math.min(99,weighted));
    installSub=[spd,eta||bytePair||(stagePrefix||msg)].filter(Boolean).join(' · ');
    if(installingTarget && !installOverlayDismissed){
      setInstallStep(stage);
      setText('instStageText', stagePrefix || msg || `${t('btn_installing')}…`);
      setText('instPct', `${installPct}%`);
      setText('instMetrics', metrics || msg || '-');
      const instFill = $('instFill');
      if(instFill) instFill.style.width = `${Math.max(3, installPct)}%`;
    }
    renderHero();
    if(installingTarget)renderVers();
  }

  if(stage==='java'&&setupJavaBusy){
    const splashMapped=24+Math.round(rawPct*0.64);
    const splashLeft=bytePair||msg||'Java 21';
    const splashRight=[spd,eta].filter(Boolean).join(' · ');
    setSplash(splashMapped,t('splash_java_dl'),splashLeft,false,splashRight);
  }
});
listenSafe<{pid:number;profile:string}>('launch-started',()=>{
  launchingBusy=false;installingTarget=null;installPct=0;installSub='';setGameRunningMode(true);
  bridgeHistory=[];bridgeConnected=false;renderBridgeLive(null);
  const b=$('barFill');b.classList.remove('indet');b.style.width='0%';$('barPct').textContent='';
  $('statusText').textContent=t('hint_running');
  renderHero();renderVers();renderSettings();
  void invoke<Settings>('get_settings').then(s=>{settings=s;void refreshPerfPreview()}).catch(()=>{});
});
listenSafe<{pid:number;profile:string}>('launch-exit',()=>{
  setGameRunningMode(false);bridgeConnected=false;resetBar();$('statusText').textContent=t('status_ready');renderHero();renderSettings();void loadMcOptions();void refreshBridgeStatus();
  void invoke<Settings>('get_settings').then(s=>{settings=s;void refreshPerfPreview()}).catch(()=>{});
});
listenSafe<TelemetrySample>('bridge-telemetry',e=>{
  bridgeConnected=true;
  bridgeHistory.push(e.payload);
  if(bridgeHistory.length>120)bridgeHistory.shift();
  renderBridgeLive(e.payload);
});
listenSafe<SessionPerfSummary>('bridge-session-summary',e=>{
  bridgeConnected=false;
  bridgeLastSummary=e.payload;
  renderBridgeLive(null);
});
async function syncAfterInstall(){
  libEpoch++;
  try{settings=await invoke<Settings>('get_settings')}catch{/* ignore */}
  await Promise.all([refreshProfiles(),refreshVersions(),refreshSystemInfo()]);
  void loadMcOptions();
  const p=activeProfile();
  if(p){selectedLoader=p.loader;selectedMc=p.mc_version;$('qVerLabel').textContent=selectedMc}
  renderQLoaders();renderQVers();renderHero();
  LIB_TYPES.forEach(t=>{libFiles[t]=undefined;libMeta[t]=undefined;libMissing[t]=undefined;void refreshLib(t,true)});
}
listenSafe<string>('version-installed',e=>{resetBar();closeInstallOverlay();toast(tf('toast_installed',{name:e.payload}));void syncAfterInstall()});
listenSafe('install-error',e=>{setGameRunningMode(false);resetBar();$('instDot')?.classList.add('err');setText('instStageText',t('inst_err_title'));setText('instMetrics',String(e));const ea=$('instErrActs');if(ea)ea.hidden=false;toast(String(e),true)});
listenSafe<{loader:string;mc:string;result:{Ok?:string;Err?:string}}>('loader-installed',e=>{resetBar();if(e.payload.result.Err){$('instDot')?.classList.add('err');setText('instStageText',t('inst_err_title'));setText('instMetrics',e.payload.result.Err);const ea=$('instErrActs');if(ea)ea.hidden=false;toast(e.payload.result.Err,true)}else{closeInstallOverlay();toast(tf('toast_installed',{name:`${loaderLabel(e.payload.loader)} ${e.payload.mc}`}))}void syncAfterInstall()});
listenSafe<{profile:string;log:string;code:number|null}>('game-crash',e=>{setGameRunningMode(false);resetBar();$('statusText').textContent=t('status_crashed');renderHero();const crashMsg=e.payload.code!==null?tf('status_crashed_code',{code:e.payload.code}):t('status_crashed');toast(`${crashMsg}: ${e.payload.profile}`,true,10000,{label:t('set_view_log'),onClick:()=>{void openGameLog(undefined,`${t('log_title')} · ${e.payload.profile}`)}})});

async function init(){
  try{
    hydrateIcons();
    setupNativeDrop();
    await refreshSystemInfo();
    void refreshBridgeStatus();
    settings=await invoke<Settings>('get_settings');
    void refreshPerfPreview();
    selectLanguage(settings.setup_done?settings.language:detectSystemLang(),false);
    if(!settings.setup_done){
      openSetupWizard(true);
      $('appWindow')?.classList.remove('app-booting');
    }
    renderSettings();
    await loadCustomWallpapers();
    renderAppearance();
    setGameRunningMode(await invoke<boolean>('minecraft_running'));
    await Promise.all([refreshProfiles(),refreshAccounts(),refreshVersions(),loadMcOptions()]);
    initSelection();
    void autoSyncServers().then(()=>refreshServers());
    $('statusText').textContent=t('status_ready');
    const activePage=document.querySelector<HTMLButtonElement>('#nav button.active')?.dataset.page||'home';
    goPage(activePage);
    const sp=document.querySelector<HTMLElement>('.set-panes');
    if(sp)sp.scrollTop=0;
    $('appWindow')?.classList.remove('app-booting');
  }catch(e){
    $('appWindow')?.classList.remove('app-booting');
    toast(tf('toast_startup_err',{msg:String(e)}),true);
  }
}

function loaderLabel(loader:string){const labels:Record<string,string>={vanilla:'Vanilla',fabric:'Fabric',quilt:'Quilt',forge:'Forge',neoforge:'NeoForge',optifine:'OptiFine'};return labels[loader.toLowerCase()]||loader.charAt(0).toUpperCase()+loader.slice(1)}
function refreshHomeStats(){
  if($('statVersions'))$('statVersions').textContent=String(versions.filter(v=>v.installed).length);
  if($('statAccounts'))$('statAccounts').textContent=String(accounts.length);
}

/* ================= SERVERS ================= */
interface ServerEntry{id:string;name:string;address:string;port:number;favorite:boolean;added_at:number;last_played_at?:number}
interface PingResult{online:boolean;latency_ms:number;players_online:number;players_max:number;motd:string;motd_raw:string;version:string;favicon:string;error:string}

let servers:ServerEntry[]=[];
const pingCache:Record<string,PingResult|undefined>={};
let srvQuery='';
let srvSort='favorite';
let srvPinging=false;

const STAR_ON=icon('star',15);
const STAR_OFF=icon('star',15);
const SRV_ICON=icon('servers',19);
const COPY_ICON=icon('copy',14);
// Minecraft-style signal strength: 5 bars, thresholds match the vanilla
// multiplayer list so a ~200ms connection still shows 4 bars (not red).
function pingBars(ms:number){return ms<150?5:ms<300?4:ms<600?3:ms<1000?2:1}
// Minecraft legacy colour codes (§0-§f) → CSS colours, so the MOTD looks
// like the vanilla multiplayer list instead of showing raw "§7" text.
const MC_COLORS:Record<string,string>={
  '0':'#000000','1':'#0000aa','2':'#00aa00','3':'#00aaaa','4':'#aa0000','5':'#aa00aa','6':'#ffaa00','7':'#aaaaaa',
  '8':'#555555','9':'#5555ff','a':'#55ff55','b':'#55ffff','c':'#ff5555','d':'#ff55ff','e':'#ffff55','f':'#ffffff',
};
const MC_FORMATS:Record<string,string>={
  'l':'font-weight:800','o':'font-style:italic','n':'text-decoration:underline','m':'text-decoration:line-through',
};
/** Clamp colours that are too bright to read on a light background. */
function clampLightColor(hex:string,mode:string):string{
  if(mode!=='light'&&mode!=='sea')return hex;
  const r=parseInt(hex.slice(1,3),16),g=parseInt(hex.slice(3,5),16),b=parseInt(hex.slice(5,7),16);
  const lum=(0.2126*r+0.7152*g+0.0722*b)/255;
  if(lum<=0.55)return hex;
  const k=0.55/lum;
  const f=(v:number)=>Math.round(v*k).toString(16).padStart(2,'0');
  return '#'+f(r)+f(g)+f(b);
}
/** Convert a legacy MOTD string into safe HTML with colours applied.
 *  mode: '' (dark) | 'light' - defaults to the app theme. */
function motdHtml(raw:string,mode?:string):string{
  const m=mode??(typeof document!=='undefined'?(document.documentElement?.dataset?.mode||''):'');
  const out:string[]=[];
  let color='';
  let fmt:string[]=[];
  let obf=false;
  let buf='';
  const flush=()=>{
    if(!buf)return;
    const style=[color?`color:${color}`:'',...fmt].filter(Boolean).join(';');
    const cls=obf?' class="mc-obf"':'';
    out.push(style||obf?`<span${cls}${style?` style="${style}"`:''}>${esc(buf)}</span>`:esc(buf));
    buf='';
  };
  for(let i=0;i<raw.length;i++){
    const c=raw[i];
    if(c==='§'&&i+1<raw.length){
      // Custom hex extension: `§#rrggbb` (emitted by the Rust SLP parser for
      // servers that send hex colours, e.g. CubeCraft's "#3AA9FF").
      if(raw[i+1]==='#'&&i+7<raw.length&&/^[0-9a-fA-F]{6}$/.test(raw.slice(i+2,i+8))){
        flush();
        color=clampLightColor('#'+raw.slice(i+2,i+8).toLowerCase(),m);
        fmt=[];
        obf=false;
        i+=7;
        continue;
      }
      const code=raw[++i].toLowerCase();
      flush();
      if(code==='r'){color='';fmt=[];obf=false}
      else if(MC_COLORS[code]){color=clampLightColor(MC_COLORS[code],m);fmt=[];obf=false}
      else if(code==='k'){obf=true}
      else if(MC_FORMATS[code]){if(!fmt.includes(MC_FORMATS[code]))fmt.push(MC_FORMATS[code])}
      continue;
    }
    buf+=c;
  }
  flush();
  return out.join('');
}

function pingClass(ms:number){const b=pingBars(ms);return b>=4?'':b>=2?'w':'r'}
function msClass(ms:number){const b=pingBars(ms);return b>=4?'good':b>=2?'mid':'bad'}
function fmtSrvHost(h:string){return h.includes(':')&&!h.startsWith('[')?`[${h}]`:h}
function srvAddr(s:ServerEntry){const h=fmtSrvHost(s.address);return s.port===25565?h:`${h}:${s.port}`}
function srvFullAddr(s:ServerEntry){return `${fmtSrvHost(s.address)}:${s.port}`}

function srvEmpty(title:string,hint:string){
  $('srvList').innerHTML=`<div class="srv-empty">${SRV_ICON}<p>${esc(title)}</p><span>${esc(hint)}</span></div>`;
}
function srvSkeleton(){
  $('srvList').innerHTML=Array.from({length:4},()=>'<div class="srv-skel"><span></span><div><i></i><i class="sm"></i></div></div>').join('');
}

function paintServers(){
  renderHomeFavServers();
  const el=$('srvList');
  if(!servers.length){srvEmpty(t('srv_empty_t'),t('srv_empty_d'));$('srvOnlineCount').textContent='0';return}
  const q=srvQuery.trim().toLowerCase();
  let rows=servers.filter(s=>!q||s.name.toLowerCase().includes(q)||s.address.toLowerCase().includes(q));
  rows=[...rows].sort((a,b)=>{
    if(srvSort==='favorite'){
      if(a.favorite!==b.favorite)return a.favorite?-1:1;
      return a.name.localeCompare(b.name);
    }
    if(srvSort==='players'){
      const d=(pingCache[b.id]?.players_online||0)-(pingCache[a.id]?.players_online||0);
      return d||a.name.localeCompare(b.name);
    }
    if(srvSort==='ping'){
      const pa=pingCache[a.id],pb=pingCache[b.id];
      if(!pa?.online&&!pb?.online)return a.name.localeCompare(b.name);
      if(!pa?.online)return 1;if(!pb?.online)return -1;
      return pa.latency_ms-pb.latency_ms;
    }
    return a.name.localeCompare(b.name);
  });
  if(!rows.length){srvEmpty(t('disc_empty_title'),t('disc_empty_hint'));return}

  el.innerHTML=rows.map(s=>{
    const p=pingCache[s.id];
    const online=!!p?.online;
    // Minecraft-style 5-bar signal meter - lit bars follow the latency
    const lit=online?pingBars(p.latency_ms):0;
    const bars=Array.from({length:5},(_,i)=>`<i class="${i<lit?'on':''}"></i>`).join('');
    const ping=p
      ?`<div class="srv-ping ${online?pingClass(p.latency_ms):'r'}">${bars}</div><span class="srv-ms ${online?msClass(p.latency_ms):'bad'}">${online?p.latency_ms+' ms':'-'}</span>`
      :`<div class="srv-ping idle">${bars}</div><span class="srv-ms">-</span>`;
    const players=online
      ?`<span class="srv-players"><b>${p.players_online}</b>/${p.players_max}</span>`
      :`<span class="srv-players off">${esc(t('label_offline'))}</span>`;
    // MOTD renders on two lines with Minecraft colours, like the vanilla list;
    // hovering shows the full plain text since rows ellipsize each line
    const motdSrc=online?(p.motd_raw||p.motd||''):'';
    const motdLines=motdSrc?motdSrc.split('\n').slice(0,2):[];
    const motdTitle=online&&p.motd?` title="${esc(p.motd)}"`:'';
    const motd=motdLines.length
      ?`<span class="srv-motd"${motdTitle}>${motdLines.map(l=>`<span>${motdHtml(l)}</span>`).join('')}</span>`
      :'';
    const safeFav=online?safeImgUrl(p.favicon,false):'';
    const icon=safeFav?`<img src="${esc(safeFav)}" alt="">`:SRV_ICON;
    return `<div class="srv-row${online?'':' off'}" data-sid="${esc(s.id)}" tabindex="0" role="button" aria-label="${esc(s.name)}">
      <button class="srv-fav${s.favorite?' on':''}" data-fav="${esc(s.id)}" title="${esc(s.favorite?t('srv_fav_rm'):t('srv_fav_add'))}" aria-pressed="${s.favorite}">${s.favorite?STAR_ON:STAR_OFF}</button>
      <span class="srv-ico${online?'':' off'}">${icon}</span>
      <span class="srv-txt">
        <span class="srv-name">${esc(s.name)}</span>
        ${motd}
        <span class="srv-meta">${esc(srvAddr(s))}${online&&p.version?' · '+esc(p.version):''}</span>
      </span>
      <span class="srv-right">
        ${players}
        ${ping}
      </span>
      <span class="srv-actions">
        <button class="srv-join" data-join="${esc(s.id)}" ${online?'':'disabled'} title="${esc(online?t('srv_join'):t('srv_offline'))}">${esc(t('home_join_btn'))}</button>
        <button class="srv-ico-btn" data-copy="${esc(s.id)}" title="${esc(t('srv_copy_short'))}">${COPY_ICON}</button>
        <button class="srv-ico-btn del" data-del="${esc(s.id)}" title="${esc(t('srv_del_tip'))}">×</button>
      </span>
    </div>`;
  }).join('');
  $('srvOnlineCount').textContent=String(servers.filter(s=>pingCache[s.id]?.online).length);
}

function renderHomeFavServers(){
  const box=$('homeFavServers');
  if(!box)return;
  const list=[...servers].sort((a,b)=>{
    const lp=(b.last_played_at||0)-(a.last_played_at||0);
    if(lp!==0)return lp;
    if(a.favorite!==b.favorite)return a.favorite?-1:1;
    return (b.added_at||0)-(a.added_at||0);
  }).slice(0,3);
  if(!list.length){
    box.innerHTML=`<div class="hfav-empty"><span>${esc(t('home_srv_empty'))}</span><button type="button" class="btn-ghost btn-sm" data-hadd>${esc(t('srv_add'))}</button></div>`;
    return;
  }
  box.innerHTML=list.map(s=>{
    const p=pingCache[s.id];
    const online=!!p?.online;
    const safeFav=online?safeImgUrl(p.favicon,false):'';
    const ico=safeFav?`<img src="${esc(safeFav)}" alt="">`:SRV_ICON;
    const meta=online
      ?`<span class="hfav-dot on"></span><span>${p.players_online}/${p.players_max}</span><span>·</span><span class="srv-ms ${msClass(p.latency_ms)}">${p.latency_ms} ms</span>`
      :`<span class="hfav-dot"></span><span>${esc(srvAddr(s))}</span>`;
    return `<div class="hfav-row${online?'':' off'}" data-hsid="${esc(s.id)}" role="button" tabindex="0">
      <span class="hfav-ico">${ico}</span>
      <span class="hfav-tx">
        <span class="hfav-name">${esc(s.name)}</span>
        <span class="hfav-meta">${meta}</span>
      </span>
      <button type="button" class="hfav-join" data-hjoin="${esc(s.id)}" ${online?'':'disabled'}>${esc(t('home_join_btn'))}</button>
    </div>`;
  }).join('');
}

$('homeFavServers')?.addEventListener('click',e=>{
  const el=e.target as HTMLElement;
  if(el.closest('[data-hadd]')){openSrvModal();return}
  const j=el.closest<HTMLButtonElement>('button[data-hjoin]');
  if(j){void joinServer(j.dataset.hjoin||'');return}
  const row=el.closest<HTMLElement>('.hfav-row');
  if(row?.dataset.hsid)openSrvDetail(row.dataset.hsid);
});
$('homeFavServers')?.addEventListener('keydown',e=>{
  if(e.key!=='Enter'&&e.key!==' ')return;
  const row=(e.target as HTMLElement).closest<HTMLElement>('.hfav-row');
  if(row?.dataset.hsid&&(e.target as HTMLElement).tagName!=='BUTTON'){e.preventDefault();openSrvDetail(row.dataset.hsid)}
});

async function refreshServers(){
  try{servers=await invoke<ServerEntry[]>('list_servers')}catch(e){toast(String(e),true);return}
  paintServers();
  void pingAll();
  startSrvAuto();
}

let lastSrvPingAt=0;
async function pingAll(){
  if(srvPinging||!servers.length)return;
  srvPinging=true;
  lastSrvPingAt=Date.now();
  try{
    const results=await invoke<[string,PingResult][]>('ping_all_servers');
    for(const [id,r] of results)pingCache[id]=r;
    paintServers();
  }catch(e){toast(String(e),true)}
  finally{srvPinging=false}
}

/* ---- auto refresh on both Home (recent servers) and Servers page ---- */
const SRV_AUTO_MS=45000;
let srvAutoTimer:number|undefined;
let srvAutoOn=true;

function isSrvVisiblePage():boolean{
  return !!document.getElementById('page-servers')?.classList.contains('active')
    ||!!document.getElementById('page-home')?.classList.contains('active');
}

function startSrvAuto(){
  stopSrvAuto();
  if(!srvAutoOn)return;
  srvAutoTimer=window.setInterval(()=>{
    if(document.hidden||running||!isSrvVisiblePage())return;
    void pingAll();
  },SRV_AUTO_MS);
}
function stopSrvAuto(){
  if(srvAutoTimer!==undefined){clearInterval(srvAutoTimer);srvAutoTimer=undefined}
}
document.addEventListener('visibilitychange',()=>{
  document.documentElement.dataset.winHidden=document.hidden?'1':'';
  if(!document.hidden&&!running&&srvAutoOn&&isSrvVisiblePage()&&Date.now()-lastSrvPingAt>30000){
    void pingAll();
  }
});

/* ---- server detail modal ---- */
let srvDetailId='';

function openSrvDetail(id:string){
  const s=servers.find(x=>x.id===id);
  if(!s)return;
  srvDetailId=id;
  const p=pingCache[id];
  const online=!!p?.online;

  $('srvDetailName').textContent=s.name;
  $('srvDetailAddr').textContent=srvFullAddr(s);
  $('srvDetailAddr').classList.toggle('live',online);

  const ico=$('srvDetailIco');
  const safeFav=online?safeImgUrl(p.favicon,false):'';
  ico.innerHTML=safeFav?`<img src="${esc(safeFav)}" alt="">`:SRV_ICON;
  ico.classList.toggle('off',!online);

  const motdSrc=online?(p.motd_raw||p.motd||''):'';
  $('srvDetailMotd').innerHTML=`<span class="srv-detail-label">${esc(t('srv_desc_empty'))}</span>`+
    (motdSrc
      ?motdSrc.split('\n').map(l=>`<span>${motdHtml(l)}</span>`).join('')
      :`<span class="srv-detail-offline">${esc(online?'-':t('srv_no_resp'))}</span>`);

  const lit=online?pingBars(p.latency_ms):0;
  const bars=Array.from({length:5},(_,i)=>`<i class="${i<lit?'on':''}"></i>`).join('');
  $('srvDetailStats').innerHTML=`
    <div class="srv-stat">
      <span class="srv-stat-label">${esc(t('set_status'))}</span>
      <span class="srv-stat-value ${online?'ok':'bad'}"><i class="srv-dot"></i>${esc(online?t('srv_online'):t('label_offline'))}</span>
    </div>
    <div class="srv-stat">
      <span class="srv-stat-label">${esc(t('srv_sort_players'))}</span>
      <span class="srv-stat-value">${online?`${p.players_online} <small>/ ${p.players_max}</small>`:'-'}</span>
    </div>
    <div class="srv-stat">
      <span class="srv-stat-label">${esc(t('srv_sort_ping'))}</span>
      <span class="srv-stat-value">
        <span class="srv-ping ${online?pingClass(p.latency_ms):'r'}">${bars}</span>
        ${online?`<b class="srv-ms ${msClass(p.latency_ms)}">${p.latency_ms} ms</b>`:'<b class="srv-ms bad">-</b>'}
      </span>
    </div>
    <div class="srv-stat">
      <span class="srv-stat-label">${esc(t('label_version'))}</span>
      <span class="srv-stat-value sm">${online&&p.version?esc(p.version):'-'}</span>
    </div>`;

  const pct=online?Math.min(100,Math.round(p.players_online/Math.max(1,p.players_max)*100)):0;
  $('srvDetailPlayers').innerHTML=online
    ?`<div class="srv-cap"><span>${esc(t('srv_sort_players'))}</span><b>${pct}%</b></div>
       <div class="srv-bar"><div class="srv-bar-fill" style="width:${pct}%"></div></div>`
    :'';

  const joinBtn=$('srvDetailJoin') as HTMLButtonElement;
  joinBtn.disabled=!online;
  joinBtn.textContent=online?t('srv_join'):t('srv_offline');

  $('srvDetailOverlay').classList.add('open');
}
function closeSrvDetail(){$('srvDetailOverlay').classList.remove('open')}

$('srvDetailClose')?.addEventListener('click',closeSrvDetail);
$('srvDetailOverlay')?.addEventListener('click',e=>{if(e.target===$('srvDetailOverlay'))closeSrvDetail()});
$('srvDetailCopy')?.addEventListener('click',()=>{
  const s=servers.find(x=>x.id===srvDetailId);
  if(!s)return;
  void navigator.clipboard?.writeText(srvFullAddr(s)).then(()=>toast(tf('srv_copied',{addr:srvFullAddr(s)}))).catch(()=>toast(t('srv_copy_fail'),true));
});
$('srvDetailJoin')?.addEventListener('click',()=>{closeSrvDetail();void joinServer(srvDetailId)});
/* Đồng bộ tự động với Minecraft - import servers.dat rồi ghi ngược lại.
   Không có nút bấm: chạy lúc khởi động và sau mỗi thay đổi danh sách. */
async function autoSyncServers(){
  try{
    const [added,total]=await invoke<[number,number]>('sync_minecraft_servers');
    if(added)toast(tf('srv_synced',{added,total}));
  }catch{/* im lặng - không chặn khởi động nếu servers.dat lỗi */}
}
function exportServers(){void invoke('export_minecraft_servers').catch(()=>{})}

$('srvList')?.addEventListener('click',e=>{
  const tEl=e.target as HTMLElement;
  const fav=tEl.closest<HTMLButtonElement>('button[data-fav]');
  if(fav){void invoke<boolean>('toggle_server_favorite',{id:fav.dataset.fav}).then(()=>refreshServers()).catch(err=>toast(String(err),true));return}
  const copy=tEl.closest<HTMLButtonElement>('button[data-copy]');
  if(copy){const s=servers.find(x=>x.id===copy.dataset.copy);if(!s)return;void navigator.clipboard?.writeText(srvFullAddr(s)).then(()=>toast(tf('srv_copied',{addr:srvFullAddr(s)}))).catch(()=>toast(t('srv_copy_fail'),true));return}
  const del=tEl.closest<HTMLButtonElement>('button[data-del]');
  if(del){const s=servers.find(x=>x.id===del.dataset.del);if(!s)return;void showConfirm(t('srv_del_title'),s.name,t('confirm_delete'),true).then(ok=>{if(ok)void invoke('delete_server',{id:s.id}).then(()=>{delete pingCache[s.id];exportServers();return refreshServers()}).catch(err=>toast(String(err),true))});return}
  const join=tEl.closest<HTMLButtonElement>('button[data-join]');
  if(join){void joinServer(join.dataset.join||'');return}
  // clicking anywhere else on the row opens the detail view
  const row=tEl.closest<HTMLElement>('.srv-row');
  if(row?.dataset.sid)openSrvDetail(row.dataset.sid);
});

// keyboard: Enter/Space on a focused row opens the detail view - but never
// steal the event from the row's own buttons (favorite/copy/delete/join).
$('srvList')?.addEventListener('keydown',e=>{
  if(e.key!=='Enter'&&e.key!==' ')return;
  const t=e.target as HTMLElement;
  if(t.closest('button,a,input,textarea,select'))return;
  const row=t.closest<HTMLElement>('.srv-row');
  if(!row?.dataset.sid)return;
  e.preventDefault();
  openSrvDetail(row.dataset.sid);
});

async function joinServer(id:string){
  if(installingTarget||launchingBusy)return;
  const s=servers.find(x=>x.id===id);
  if(!s)return;
  if(!activeAccount()){goPage('account');toast(t('hint_need_acc'),true);return}
  const targetProfile=selectedCombo()||activeProfile();
  if(!targetProfile){goPage('versions');toast(t('toast_install_ver_first'),true);return}
  try{
    if(settings)settings.active_profile=targetProfile.id;
    await invoke('set_active_profile',{id:targetProfile.id});
    launchingBusy=true;
    installSub=`${loaderLabel(targetProfile.loader)} ${targetProfile.mc_version}`;
    renderHero();
    $('statusText').textContent=tf('srv_joining',{name:s.name});
    setBar(true);
    await invoke('launch_server',{id});
    s.last_played_at=Math.floor(Date.now()/1000);
    renderHomeFavServers();
  }catch(e){resetBar();toast(String(e),true)}
}

$('srvSearch')?.addEventListener('input',e=>{srvQuery=(e.target as HTMLInputElement).value;paintServers()});

// sort dropdown (matches the app's .dropdown/.menu component)
const srvSortDd=document.querySelector<HTMLElement>('.srv-sort-dd');
const SRV_SORT_KEY:Record<string,string>={favorite:'srv_sort_fav',name:'srv_sort_name',players:'srv_sort_players',ping:'srv_sort_ping'};
function closeSrvSort(){srvSortDd?.classList.remove('open');$('srvSortMenu')?.classList.remove('open')}
function setSrvSort(v:string){
  srvSort=v;
  $('srvSortLabel').textContent=t(SRV_SORT_KEY[v]||'srv_sort_fav');
  document.querySelectorAll<HTMLButtonElement>('#srvSortList button').forEach(b=>{
    const on=b.dataset.sort===v;
    b.classList.toggle('sel',on);
    b.setAttribute('aria-selected',String(on));
    const check=b.querySelector('.dd-check');
    if(on&&!check)b.insertAdjacentHTML('beforeend',`<span class="dd-check">${icon('checkMini',13)}</span>`);
    if(!on&&check)check.remove();
  });
  paintServers();
}
$('srvSortBtn')?.addEventListener('click',e=>{
  e.stopPropagation();
  const open=!$('srvSortMenu')?.classList.contains('open');
  srvSortDd?.classList.toggle('open',open);
  $('srvSortMenu')?.classList.toggle('open',open);
});
$('srvSortList')?.addEventListener('click',e=>{
  const b=(e.target as HTMLElement).closest<HTMLButtonElement>('button[data-sort]');
  if(!b)return;
  setSrvSort(b.dataset.sort||'favorite');
  closeSrvSort();
});
document.addEventListener('click',e=>{if(!srvSortDd?.contains(e.target as Node))closeSrvSort()});
document.addEventListener('keydown',e=>{if(e.key==='Escape')closeSrvSort()});

$('srvRefreshAll')?.addEventListener('click',()=>{void pingAll()});

function openSrvModal(){($('srvName') as HTMLInputElement).value='';($('srvAddress') as HTMLInputElement).value='';$('srvPreview').hidden=true;$('srvPreview').className='srv-preview';$('srvOverlay').classList.add('open');setTimeout(()=>$('srvAddress').focus(),60)}
function closeSrvModal(){$('srvOverlay').classList.remove('open')}
$('srvAddBtn')?.addEventListener('click',openSrvModal);
$('srvCancel')?.addEventListener('click',closeSrvModal);
$('srvClose')?.addEventListener('click',closeSrvModal);
$('srvOverlay')?.addEventListener('click',e=>{if(e.target===$('srvOverlay'))closeSrvModal()});
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&$('srvOverlay').classList.contains('open'))closeSrvModal()});

$('srvTest')?.addEventListener('click',()=>{
  const addr=($('srvAddress') as HTMLInputElement).value.trim();
  if(!addr){toast(t('srv_addr_req'),true);return}
  const box=$('srvPreview');
  box.hidden=false;box.className='srv-preview';box.textContent=t('srv_pinging');
  void invoke<PingResult>('ping_address',{address:addr}).then(r=>{
    if(!r.online){box.className='srv-preview err';box.textContent=r.error||t('srv_no_resp');return}
    box.className='srv-preview ok';
    box.innerHTML=`<b>${motdHtml(r.motd_raw||r.motd||'-')}</b><span>${r.players_online} / ${r.players_max} ${esc(t('srv_online'))} · ${r.latency_ms} ms${r.version?' · '+esc(r.version):''}</span>`;
  }).catch(e=>{box.className='srv-preview err';box.textContent=String(e)});
});

$('srvSave')?.addEventListener('click',()=>{
  const name=($('srvName') as HTMLInputElement).value.trim();
  const address=($('srvAddress') as HTMLInputElement).value.trim();
  if(!address){toast(t('srv_addr_req'),true);return}
  void invoke<ServerEntry>('add_server',{name,address}).then(s=>{
    closeSrvModal();
    toast(tf('srv_added',{name:s.name}));
    exportServers();
    return refreshServers();
  }).catch(e=>toast(String(e),true));
});
$('srvAddress')?.addEventListener('keydown',e=>{if((e as KeyboardEvent).key==='Enter')$('srvSave')?.click()});


/* ================= DISCOVER CATALOG (Mods / Resource Packs / Shaders) ================= */
interface CatalogHit {
  project_id: string;
  slug: string;
  title: string;
  author: string;
  description: string;
  icon_url: string;
  downloads: number;
  follows: number;
  categories: string[];
  versions: string[];
}
interface CatalogVersion {
  id: string;
  name: string;
  version_number: string;
  version_type: string;
  game_versions: string[];
  loaders: string[];
  filename: string;
  size: number;
}
interface CatalogProject {
  id: string;
  slug: string;
  title: string;
  description: string;
  body: string;
  icon_url: string;
  downloads: number;
  followers: number;
  categories: string[];
  source_url: string;
  versions: CatalogVersion[];
}

const DISC_CATS: Record<LibType, Array<{ id: string; key?: string; label?: string }>> = {
  mod: [
    { id: '', key: 'disc_all_cat' },
    { id: 'optimization', key: 'disc_cat_opt' },
    { id: 'utility', key: 'disc_cat_util' },
    { id: 'adventure', key: 'disc_cat_adv' },
    { id: 'technology', key: 'disc_cat_tech' },
    { id: 'magic', key: 'disc_cat_magic' },
    { id: 'decoration', key: 'disc_cat_decor' },
  ],
  resourcepack: [
    { id: '', key: 'disc_all_cat' },
    { id: '16x', label: '16x' },
    { id: '32x', label: '32x' },
    { id: 'realistic', key: 'disc_cat_real' },
    { id: 'simplistic', key: 'disc_cat_simple' },
    { id: 'tweaks', key: 'disc_cat_tweaks' },
    { id: 'gui', label: 'GUI' },
  ],
  shaderpack: [
    { id: '', key: 'disc_all_cat' },
    { id: 'vanilla-like', key: 'disc_cat_vanilla' },
    { id: 'realistic', key: 'disc_cat_real' },
    { id: 'fantasy', key: 'disc_cat_fantasy' },
    { id: 'low', key: 'disc_cat_low' },
    { id: 'high', key: 'disc_cat_high' },
    { id: 'pbr', label: 'PBR' },
  ],
};

let discType: LibType = 'mod';
let discQuery = '';
let discCategory = '';
let discSort = 'relevance';
let discMatchVer = true;
let discHits: CatalogHit[] = [];
let discTotal = 0;
let discLoadedOnce = false;
let discLoading = false;
let discEpoch = 0;
let discDebounce = 0;
const discInstalling = new Set<string>();
let activeDetailProject: CatalogProject | null = null;

function openDiscover(tType: LibType) {
  discType = tType || 'mod';
  discCategory = '';
  document.querySelectorAll<HTMLButtonElement>('#discTabs .lc-tab').forEach((b) => {
    const on = b.dataset.dtab === discType;
    b.classList.toggle('active', on);
    b.setAttribute('aria-selected', String(on));
  });
  goPage('discover');
  void fetchCatalog(true);
}

function fmtDownloads(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return String(n);
}

function activeDiscTarget() {
  const combo = selectedCombo() || activeProfile();
  return {
    loader: (combo?.loader || selectedLoader || 'vanilla').toLowerCase(),
    mc: combo?.mc_version || selectedMc || '',
  };
}

/* Packs added by hand carry no Modrinth slug and their file names rarely match it
   verbatim ("Faithful 32x - 1.21.zip" vs "faithful-32x"), so compare with
   separators and case stripped. */
const compactName = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, '');

function isCatalogInstalled(hit: Pick<CatalogHit, 'slug' | 'title'>): boolean {
  const slug = compactName(hit.slug);
  const title = compactName(hit.title);
  for (const m of Object.values(libMeta[discType] || {})) {
    if (!m) continue;
    if (m.mod_id && compactName(m.mod_id) === slug) return true;
    if (m.title && compactName(m.title) === title) return true;
  }
  return (libFiles[discType] || []).some((f) => {
    const name = compactName(stripped(f.name));
    return (!!slug && name.includes(slug)) || (!!title && name.includes(title));
  });
}

function syncDiscContextPill() {
  const ico = $<HTMLImageElement>('discCtxIco');
  const name = $('discCtxName');
  const list = $('discCtxList');
  const { loader, mc } = activeDiscTarget();
  if (ico) ico.src = LOADER_ICON[loader] || LOADER_ICON.vanilla;
  if (name) name.textContent = mc ? `${loaderLabel(loader)} ${mc}` : loaderLabel(loader);
  if (list) {
    const sorted = [...profiles].sort(
      (x, y) => cmpMcVerDesc(x.mc_version, y.mc_version) || x.loader.localeCompare(y.loader),
    );
    const items = sorted
      .map((p) => {
        const on = p.loader === loader && p.mc_version === mc;
        const lico = LOADER_ICON[p.loader] || LOADER_ICON.vanilla;
        return `<button type="button" class="${on ? 'sel' : ''}" data-dprof-id="${esc(p.id)}">
          <span class="prof-opt-main"><img src="${esc(lico)}" alt=""><span class="prof-opt-tx"><b>${esc(loaderLabel(p.loader))}</b><small>${esc(p.mc_version)}</small></span></span>
          ${on ? `<span class="dd-check">${icon('checkMini', 13)}</span>` : ''}
        </button>`;
      })
      .join('');
    list.innerHTML =
      items +
      `<button type="button" class="prof-opt-add" data-dprof-more="1"><span class="prof-opt-main">${icon('plus', 13)}<span>${esc(t('lib_prof_install'))}</span></span></button>`;
  }
  renderDiscNotice();
}

function renderDiscNotice() {
  const box = $('discNotice');
  if (!box) return;
  const { loader, mc } = activeDiscTarget();
  if (discType === 'mod' && loader === 'vanilla' && mc) {
    const hasFabric = profiles.some((p) => p.mc_version === mc && p.loader === 'fabric');
    box.hidden = false;
    box.innerHTML = `<span class="disc-notice-tx">${icon('warning', 15)}<span>${esc(tf('disc_vanilla_warn', { mc }))}</span></span>
      <button type="button" class="btn-primary btn-sm" id="discFixLoader">${esc(hasFabric ? tf('disc_switch_fabric', { mc }) : tf('disc_install_fabric', { mc }))}</button>`;
    $('discFixLoader')?.addEventListener('click', () => {
      if (hasFabric) {
        selectedLoader = 'fabric';
        renderQLoaders();
        renderQVers();
        renderHero();
        void activateInstalledSelection().then(() => {
          syncDiscContextPill();
          void fetchCatalog(true);
        });
      } else {
        void install('fabric', mc);
      }
    });
    return;
  }
  if (discType === 'shaderpack') {
    const mods = libFiles.mod || [];
    const meta = libMeta.mod || {};
    const hasShaderMod = mods.some((f) => {
      const m = meta[f.name];
      const hay = `${f.name} ${m?.mod_id || ''} ${m?.title || ''}`.toLowerCase();
      return hay.includes('iris') || hay.includes('oculus') || hay.includes('optifine');
    });
    if (!hasShaderMod && loader !== 'vanilla') {
      box.hidden = false;
      box.innerHTML = `<span class="disc-notice-tx">${icon('sparkle', 15)}<span>${esc(t('disc_shader_warn'))}</span></span>
        <button type="button" class="btn-ghost btn-sm" id="discFindIris">${esc(t('disc_find_iris'))}</button>`;
      $('discFindIris')?.addEventListener('click', () => {
        discType = 'mod';
        discQuery = 'iris';
        const si = $<HTMLInputElement>('discSearch');
        if (si) si.value = 'iris';
        document.querySelectorAll<HTMLButtonElement>('#discTabs .lc-tab').forEach((b) => {
          const on = b.dataset.dtab === 'mod';
          b.classList.toggle('active', on);
          b.setAttribute('aria-selected', String(on));
        });
        renderDiscCategories();
        void fetchCatalog(true);
      });
      return;
    }
  }
  box.hidden = true;
  box.innerHTML = '';
}

function renderDiscCategories() {
  const box = $('discCats');
  if (!box) return;
  const list = DISC_CATS[discType] || DISC_CATS.mod;
  box.innerHTML = list
    .map(
      (c) =>
        `<button type="button" class="lc-loader-chip${discCategory === c.id ? ' on' : ''}" data-dcat="${esc(c.id)}">${esc(c.key ? t(c.key) : c.label || c.id)}</button>`,
    )
    .join('');
}

function paintCatalog() {
  const grid = $('discGrid');
  if (!grid) return;
  renderDiscCategories();
  renderDiscNotice();

  if (discLoading && !discHits.length) {
    grid.innerHTML = Array.from(
      { length: 7 },
      () => '<div class="lib2-skel"><span></span><div class="lib2-skel-tx"><i></i><i class="sm"></i></div></div>',
    ).join('');
    return;
  }
  if (!discHits.length) {
    grid.innerHTML = `<div class="lib2-empty">${icon('compass', 40)}<b>${esc(t('disc_empty_title'))}</b><span>${esc(t('disc_empty_hint'))}</span></div>`;
    return;
  }

  const rowsHtml = discHits
    .map((h) => {
      const busy = discInstalling.has(h.project_id);
      const installed = isCatalogInstalled(h);
      const tags = (h.categories || []).slice(0, 3).join(' · ');
      const glyph = discType === 'resourcepack' ? 'package' : discType === 'shaderpack' ? 'sparkle' : 'cube';
      const safeIcon = safeImgUrl(h.icon_url, true);
      const icoHtml = safeIcon
        ? `<img src="${esc(safeIcon)}" alt="" loading="lazy">`
        : icon(glyph, 20);
      const actHtml = busy
        ? `<button type="button" class="disc-btn-inst" disabled><span class="spinner"></span><span>${esc(t('setup_installing'))}</span></button>`
        : installed
          ? `<span class="disc-btn-done">${icon('checkMini', 13)}<span>${esc(t('disc_installed'))}</span></span>`
          : `<button type="button" class="disc-btn-inst" data-dinst="${esc(h.project_id)}">${icon('download', 13)}<span>${esc(t('disc_install'))}</span></button>`;

      return `<div class="clean-row disc-row" data-dpid="${esc(h.project_id)}" tabindex="0" role="button">
        <span class="cr-ico">${icoHtml}</span>
        <div class="cr-main">
          <div class="cr-title"><b>${esc(h.title)}</b>${h.author ? `<span>${esc(h.author)}</span>` : ''}</div>
          <div class="cr-desc">${esc(h.description || '')}</div>
        </div>
        <div class="disc-stats">
          <b>${fmtDownloads(h.downloads)} ${esc(t('disc_dl_unit'))}</b>
          <span>${esc(tags || discType)}</span>
        </div>
        <div class="disc-inst-wrap">${actHtml}</div>
      </div>`;
    })
    .join('');

  const moreHtml =
    discHits.length < discTotal
      ? `<div class="disc-more-row"><button type="button" class="btn-ghost btn-sm" id="discLoadMore" ${discLoading ? 'disabled' : ''}>${discLoading ? esc(t('setup_preparing')) : `${esc(t('disc_load_more'))} (${discHits.length} / ${discTotal.toLocaleString()})`}</button></div>`
      : '';

  grid.innerHTML = rowsHtml + moreHtml;
  $('discLoadMore')?.addEventListener('click', () => void fetchCatalog(false));
}

async function fetchCatalog(reset = true) {
  if (!hasTauri) return;
  const ep = ++discEpoch;
  if (reset) {
    discHits = [];
    discTotal = 0;
  }
  discLoading = true;
  discLoadedOnce = true;
  paintCatalog();
  const { loader, mc } = activeDiscTarget();
  try {
    const res = await invoke<{ hits: CatalogHit[]; total_hits: number }>('search_catalog', {
      ptype: discType,
      query: discQuery,
      mcVersion: discMatchVer && mc ? mc : null,
      loader: discType === 'mod' && loader !== 'vanilla' ? loader : null,
      category: discCategory || null,
      sort: discSort,
      offset: reset ? 0 : discHits.length,
      limit: 20,
    });
    if (ep !== discEpoch) return;
    discHits = reset ? res.hits : [...discHits, ...res.hits];
    discTotal = res.total_hits || discHits.length;
  } catch (e) {
    if (ep === discEpoch) toast(String(e), true);
  } finally {
    if (ep === discEpoch) {
      discLoading = false;
      paintCatalog();
    }
  }
}

async function ensureCatalogLoaded() {
  if (!discLoadedOnce) {
    await fetchCatalog(true);
  } else {
    paintCatalog();
  }
}

let catDetEpoch = 0;

async function installCatalogProject(projectId: string, versionId?: string) {
  if (discInstalling.has(projectId)) return;
  const targetType = discType;
  discInstalling.add(projectId);
  paintCatalog();
  syncCatDetInstall();

  const { loader, mc } = activeDiscTarget();
  try {
    const res = await invoke<{ filename: string; title: string; installed_deps: string[] }>(
      'install_catalog_item',
      {
        ptype: targetType,
        projectId,
        versionId: versionId || null,
        mcVersion: discMatchVer && mc ? mc : null,
        loader: targetType === 'mod' && loader !== 'vanilla' ? loader : null,
      },
    );
    libFiles[targetType] = undefined;
    libMeta[targetType] = undefined;
    libMissing[targetType] = undefined;
    await refreshLib(targetType, true);
    if (res.installed_deps?.length) {
      toast(tf('disc_installed_deps', { title: res.title, deps: res.installed_deps.join(', ') }));
    } else {
      toast(tf('toast_installed', { name: res.title }));
    }
  } catch (e) {
    toast(String(e), true);
  } finally {
    discInstalling.delete(projectId);
    paintCatalog();
    syncCatDetInstall();
  }
}

async function openCatalogDetail(projectId: string) {
  const overlay = $('catalogDetailOverlay');
  if (!overlay) return;
  const ep = ++catDetEpoch;
  activeDetailProject = null;
  const hit = discHits.find((h) => h.project_id === projectId);
  setText('catDetTitle', hit?.title || t('setup_preparing'));
  setText('catDetSub', hit ? `${hit.author} · ${fmtDownloads(hit.downloads)} ${t('disc_dl_unit')}` : t('setup_preparing'));
  const icoEl = $('catDetIco');
  if (icoEl) {
    const safeHitIco = safeImgUrl(hit?.icon_url, true);
    icoEl.innerHTML = safeHitIco ? `<img src="${esc(safeHitIco)}" alt="">` : icon('cube', 24);
  }
  const bodyEl = $('catDetBody');
  if (bodyEl) bodyEl.innerHTML = `<div class="log-empty-msg">${esc(t('disc_loading_det'))}</div>`;
  const sel = $<HTMLSelectElement>('catDetVerSelect');
  if (sel) sel.innerHTML = '';
  syncCatDetInstall();
  overlay.classList.add('open');

  const { loader, mc } = activeDiscTarget();
  try {
    const proj = await invoke<CatalogProject>('get_catalog_project', {
      projectId,
      ptype: discType,
      mcVersion: discMatchVer && mc ? mc : null,
      loader: discType === 'mod' && loader !== 'vanilla' ? loader : null,
    });
    if (ep !== catDetEpoch) return;
    activeDetailProject = proj;
    setText('catDetTitle', proj.title);
    setText('catDetSub', `${fmtDownloads(proj.downloads)} ${t('disc_dl_unit')} · ${proj.followers.toLocaleString()}`);
    if (bodyEl) bodyEl.innerHTML = renderMarkdown(proj.body || proj.description || '');
    if (sel) {
      sel.innerHTML = proj.versions.length
        ? proj.versions
            .map(
              (v) =>
                `<option value="${esc(v.id)}">${esc(v.version_number || v.name)} (${esc(v.game_versions.slice(0, 3).join(', '))} · ${fmtBytes(v.size)})</option>`,
            )
            .join('')
        : '<option value="">-</option>';
    }
    syncCatDetInstall();
  } catch (e) {
    if (ep === catDetEpoch && bodyEl) bodyEl.textContent = String(e);
  }
}

/* The detail modal is reachable from rows that are already installed, so its
   button must mirror the same installed/busy state the row shows. */
function syncCatDetInstall() {
  const btn = $<HTMLButtonElement>('catDetInstall');
  if (!btn) return;
  const proj = activeDetailProject;
  const busy = !!proj && discInstalling.has(proj.id);
  const installed = !!proj && isCatalogInstalled(proj);
  btn.textContent = t(busy ? 'setup_installing' : installed ? 'disc_installed' : 'disc_install');
  btn.disabled = !proj || busy || installed || proj.versions.length === 0;
}

function closeCatalogDetail() {
  catDetEpoch++;
  $('catalogDetailOverlay')?.classList.remove('open');
}

document.querySelectorAll<HTMLButtonElement>('#discTabs .lc-tab').forEach((b) =>
  b.addEventListener('click', () => {
    discType = (b.dataset.dtab as LibType) || 'mod';
    discCategory = '';
    document.querySelectorAll<HTMLButtonElement>('#discTabs .lc-tab').forEach((x) => {
      const on = x === b;
      x.classList.toggle('active', on);
      x.setAttribute('aria-selected', String(on));
    });
    void fetchCatalog(true);
  }),
);
$('discGoLib')?.addEventListener('click', () => openLibrary(LIB_TAB[discType]));
$('discMatchVer')?.addEventListener('click', () => {
  discMatchVer = !discMatchVer;
  $('discMatchVer')?.classList.toggle('on', discMatchVer);
  void fetchCatalog(true);
});
$('discSearch')?.addEventListener('input', (e) => {
  discQuery = (e.target as HTMLInputElement).value || '';
  window.clearTimeout(discDebounce);
  discDebounce = window.setTimeout(() => void fetchCatalog(true), 280);
});
$('discCats')?.addEventListener('click', (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-dcat]');
  if (!b) return;
  discCategory = b.dataset.dcat || '';
  void fetchCatalog(true);
});
const discCtxDd = $('discCtxDd'), discCtxBtn = $('discCtxBtn'), discCtxMenu = $('discCtxMenu');
function closeDiscCtx() {
  discCtxDd?.classList.remove('open');
  discCtxMenu?.classList.remove('open');
  discCtxBtn?.setAttribute('aria-expanded', 'false');
}
discCtxBtn?.addEventListener('click', (e) => {
  e.stopPropagation();
  syncDiscContextPill();
  const open = !discCtxMenu?.classList.contains('open');
  discCtxDd?.classList.toggle('open', open);
  discCtxMenu?.classList.toggle('open', open);
  discCtxBtn.setAttribute('aria-expanded', String(open));
});
$('discCtxList')?.addEventListener('click', (e) => {
  const addBtn = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-dprof-more]');
  if (addBtn) {
    closeDiscCtx();
    goPage('versions');
    return;
  }
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-dprof-id]');
  if (!b) return;
  const prof = profiles.find((p) => p.id === b.dataset.dprofId);
  closeDiscCtx();
  if (!prof) return;
  selectedLoader = prof.loader;
  selectedMc = prof.mc_version;
  $('qVerLabel').textContent = selectedMc || t('label_pick_ver');
  renderQLoaders();
  renderQVers();
  renderHero();
  void activateInstalledSelection().then(() => {
    syncDiscContextPill();
    void fetchCatalog(true);
  });
});
document.addEventListener('click', (e) => {
  if (!discCtxDd?.contains(e.target as Node)) closeDiscCtx();
});

const discSortBtn = $('discSortBtn'), discSortMenu = $('discSortMenu');
discSortBtn?.addEventListener('click', (e) => {
  e.stopPropagation();
  const open = discSortMenu.classList.toggle('open');
  discSortBtn.setAttribute('aria-expanded', String(open));
});
discSortMenu?.addEventListener('click', (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-dsort]');
  if (!b) return;
  discSort = b.dataset.dsort || 'relevance';
  discSortMenu.querySelectorAll('button').forEach((x) => x.classList.toggle('sel', x === b));
  setText('discSortLabel', b.textContent || t('disc_sort_rel'));
  discSortMenu.classList.remove('open');
  discSortBtn?.setAttribute('aria-expanded', 'false');
  void fetchCatalog(true);
});
document.addEventListener('click', () => {
  discSortMenu?.classList.remove('open');
  discSortBtn?.setAttribute('aria-expanded', 'false');
});

$('discGrid')?.addEventListener('keydown', (e) => {
  if (e.key !== 'Enter' && e.key !== ' ') return;
  const target = e.target as HTMLElement;
  if (target.tagName === 'BUTTON') return;
  const row = target.closest<HTMLElement>('.disc-row');
  if (row?.dataset.dpid) {
    e.preventDefault();
    void openCatalogDetail(row.dataset.dpid);
  }
});
$('discGrid')?.addEventListener('click', (e) => {
  const tEl = e.target as HTMLElement;
  const inst = tEl.closest<HTMLButtonElement>('button[data-dinst]');
  if (inst) {
    e.stopPropagation();
    void installCatalogProject(inst.dataset.dinst || '');
    return;
  }
  const row = tEl.closest<HTMLElement>('.disc-row');
  if (row?.dataset.dpid) {
    void openCatalogDetail(row.dataset.dpid);
  }
});
$('catDetailClose')?.addEventListener('click', closeCatalogDetail);
$('catalogDetailOverlay')?.addEventListener('click', (e) => {
  if (e.target === $('catalogDetailOverlay')) closeCatalogDetail();
});
$('catDetExt')?.addEventListener('click', () => {
  if (!activeDetailProject) return;
  const sub = discType === 'resourcepack' ? 'resourcepack' : discType === 'shaderpack' ? 'shader' : 'mod';
  void invoke('open_url', { url: `https://modrinth.com/${sub}/${encodeURIComponent(activeDetailProject.slug)}` }).catch((e) =>
    toast(String(e), true),
  );
});
$('catDetInstall')?.addEventListener('click', () => {
  if (!activeDetailProject) return;
  const vid = $<HTMLSelectElement>('catDetVerSelect')?.value || undefined;
  void installCatalogProject(activeDetailProject.id, vid);
});

/* ================= SKIN & CAPE WARDROBE STUDIO ================= */
interface CustomWardrobeItem {
  id: string;
  name: string;
  model?: string;
  added_at: number;
  data_url: string;
}
interface WardrobeState {
  name: string;
  model: SkinModel;
  skin_id: string | null;
  skin_name?: string | null;
  cape_id: string | null;
  cape_name?: string | null;
  skin_data_url: string | null;
  cape_data_url: string | null;
  custom_skins: CustomWardrobeItem[];
  custom_capes: CustomWardrobeItem[];
}
interface OnlineSkinHit {
  id: string;
  name: string;
  model: SkinModel;
  uses: number;
  preview_url: string;
  texture_url: string;
}
interface OnlineCapeHit {
  id: string;
  name: string;
  uses: number;
  preview_url: string;
  texture_url: string;
}

let wardrobeViewer: SkinViewer3D | null = null;
let wardrobeInitAttempted = false;
function ensureWardrobeViewer(): SkinViewer3D | null {
  if (wardrobeViewer || wardrobeInitAttempted) return wardrobeViewer;
  wardrobeInitAttempted = true;
  const el = document.getElementById('wardrobeCanvas') as HTMLCanvasElement | null;
  if (el) {
    try {
      wardrobeViewer = new SkinViewer3D(el);
    } catch {
      wardrobeViewer = null;
    }
  }
  return wardrobeViewer;
}

type WardTab = 'skins' | 'capes' | 'saved';
let wardTab: WardTab = 'skins';
let wardQuery = '';
let wardTag = 'popular';
let wardWalking = true;
let wardAutoRotate = true;
let wardState: WardrobeState | null = null;
let wardOnlineSkins: OnlineSkinHit[] = [];
let wardOnlineCapes: OnlineCapeHit[] = [];
let wardSkinsMore = false;
let wardCapesMore = false;
let wardLoading = false;
let wardLoadedSkinsOnce = false;
let wardLoadedCapesOnce = false;
let wardEpoch = 0;
let wardDebounce = 0;
let wardEquippingId = '';

const WARD_SKIN_TAGS: Array<{ id: string; key?: string; label?: string; query: string; order?: string }> = [
  { id: 'popular', key: 'ward_tag_popular', query: '', order: 'MOST_USED' },
  { id: 'latest', key: 'ward_tag_newest', query: '', order: 'LATEST' },
  { id: 'knight', key: 'ward_tag_knight', query: 'knight' },
  { id: 'anime', key: 'ward_tag_anime', query: 'anime' },
  { id: 'winter', key: 'ward_tag_winter', query: 'winter' },
  { id: 'girl', key: 'ward_tag_girl', query: 'girl' },
  { id: 'boy', key: 'ward_tag_boy', query: 'boy' },
  { id: 'pvp', label: 'PvP', query: 'pvp' },
];

const WARD_CAPE_TAGS: Array<{ id: string; key?: string; label?: string; query: string; kind: 'official' | 'community' }> = [
  { id: 'official', key: 'ward_tag_cape_mc', query: '', kind: 'official' },
  { id: 'community', key: 'ward_tag_cape_comm', query: '', kind: 'community' },
  { id: 'winter', key: 'ward_tag_winter', query: 'winter', kind: 'community' },
  { id: 'anime', key: 'ward_tag_anime', query: 'anime', kind: 'community' },
];

function bytesToBase64(bytes: Uint8Array): string {
  let bin = '';
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return btoa(bin);
}

async function urlToBase64(url: string): Promise<string> {
  const resp = await fetch(url);
  if (!resp.ok) throw new Error(`Failed to load asset (${resp.status})`);
  return bytesToBase64(new Uint8Array(await resp.arrayBuffer()));
}

async function syncWardrobeAccountsPill() {
  const a = activeAccount();
  setText('wardAccName', a ? a.name : t('acc_not_logged'));
  const mini = $('wardAccMini');
  if (mini) {
    const h = a ? await accountHead(a) : '';
    mini.innerHTML = h ? `<img src="${h}" alt="">` : defaultFace;
  }
  const list = $('wardAccList');
  if (list) {
    list.innerHTML = accounts.length
      ? accounts
          .map(
            (acc) =>
              `<button type="button" class="${acc.active ? 'sel' : ''}" data-waid="${esc(acc.id)}">
                <span class="prof-opt-main"><b>${esc(acc.name)}</b></span>
                ${acc.active ? `<span class="dd-check">${icon('checkMini', 13)}</span>` : ''}
              </button>`,
          )
          .join('')
      : `<button type="button" data-wacc-add="1"><span>${esc(t('acc_add_short'))}</span></button>`;
  }
}

function applyWardrobeState(st: WardrobeState | null) {
  wardState = st;
  const model: SkinModel = st?.model === 'slim' ? 'slim' : 'classic';
  markSeg('wardModelSeg', 'wmodel', model);
  wardrobeViewer?.setModel(model);
  void wardrobeViewer?.setSkin(st?.skin_data_url || null);
  void wardrobeViewer?.setCape(st?.cape_data_url || null);

  const skinLabel = !st?.skin_data_url
    ? 'Steve'
    : st.skin_name ||
      st.custom_skins.find((c) => c.id === st.skin_id)?.name ||
      SKIN_PRESETS.find((p) => p.id === st.skin_id)?.name ||
      'Custom';
  const capeLabel = !st?.cape_data_url
    ? '-'
    : st.cape_name ||
      st.custom_capes.find((c) => c.id === st.cape_id)?.name ||
      CAPE_PRESETS.find((p) => p.id === st.cape_id)?.name ||
      'Custom';

  setText('wardEqSkin', skinLabel);
  setText('wardEqCape', capeLabel);
  const rmSkin = $('wardRmSkin');
  if (rmSkin) rmSkin.hidden = !st?.skin_data_url;
  const rmCape = $('wardRmCape');
  if (rmCape) rmCape.hidden = !st?.cape_data_url;

  const savedTotal = (st?.custom_skins.length || 0) + (st?.custom_capes.length || 0);
  setText('wardSavedCount', String(savedTotal));
  renderWardrobeCatalog();
}

async function fetchOnlineWardrobe(reset = true) {
  if (!hasTauri || wardTab === 'saved') {
    renderWardrobeCatalog();
    return;
  }
  const ep = ++wardEpoch;
  wardLoading = true;
  if (reset) {
    if (wardTab === 'skins') wardOnlineSkins = [];
    else wardOnlineCapes = [];
  }
  renderWardrobeCatalog();

  try {
    if (wardTab === 'skins') {
      const tagDef = WARD_SKIN_TAGS.find((x) => x.id === wardTag) || WARD_SKIN_TAGS[0];
      const effectiveQ = wardQuery.trim() || tagDef.query;
      const order = wardQuery.trim() ? 'MOST_USED' : tagDef.order || 'MOST_USED';
      const offset = reset ? 0 : wardOnlineSkins.length;
      const res = await invoke<{ items: OnlineSkinHit[]; has_more: boolean }>('search_online_skins', {
        query: effectiveQ,
        order,
        offset,
      });
      if (ep !== wardEpoch) return;
      wardOnlineSkins = reset ? res.items : [...wardOnlineSkins, ...res.items];
      wardSkinsMore = !!res.has_more;
      wardLoadedSkinsOnce = true;
    } else if (wardTab === 'capes') {
      const tagDef = WARD_CAPE_TAGS.find((x) => x.id === wardTag) || WARD_CAPE_TAGS[0];
      const effectiveQ = wardQuery.trim() || tagDef.query;
      const kind = wardQuery.trim() ? 'community' : tagDef.kind;
      const offset = reset ? 0 : wardOnlineCapes.length;
      const res = await invoke<{ items: OnlineCapeHit[]; has_more: boolean }>('search_online_capes', {
        query: effectiveQ,
        kind,
        offset,
      });
      if (ep !== wardEpoch) return;
      wardOnlineCapes = reset ? res.items : [...wardOnlineCapes, ...res.items];
      wardCapesMore = !!res.has_more;
      wardLoadedCapesOnce = true;
    }
  } catch (e) {
    if (ep === wardEpoch) toast(String(e), true);
  } finally {
    if (ep === wardEpoch) {
      wardLoading = false;
      renderWardrobeCatalog();
    }
  }
}

async function refreshWardrobe() {
  await syncWardrobeAccountsPill();
  const a = activeAccount();
  if (a && hasTauri) {
    try {
      const st = await invoke<WardrobeState>('get_wardrobe_state', { name: a.name });
      applyWardrobeState(st);
    } catch (e) {
      toast(String(e), true);
    }
  } else {
    applyWardrobeState(null);
  }
  if (wardTab === 'skins' && !wardLoadedSkinsOnce) {
    void fetchOnlineWardrobe(true);
  } else if (wardTab === 'capes' && !wardLoadedCapesOnce) {
    void fetchOnlineWardrobe(true);
  }
}

function renderWardrobeCategories() {
  const box = $('wardCatChips');
  if (!box) return;
  if (wardTab === 'saved') {
    box.hidden = true;
    box.innerHTML = '';
    return;
  }
  box.hidden = false;
  if (wardTab === 'skins') {
    if (!WARD_SKIN_TAGS.some((x) => x.id === wardTag)) wardTag = 'popular';
    box.innerHTML = WARD_SKIN_TAGS.map(
      (c) =>
        `<button type="button" class="lc-loader-chip${wardTag === c.id && !wardQuery.trim() ? ' on' : ''}" data-wtag="${esc(c.id)}">${esc(c.key ? t(c.key) : c.label || c.id)}</button>`,
    ).join('');
  } else {
    if (!WARD_CAPE_TAGS.some((x) => x.id === wardTag)) wardTag = 'official';
    box.innerHTML = WARD_CAPE_TAGS.map(
      (c) =>
        `<button type="button" class="lc-loader-chip${wardTag === c.id && !wardQuery.trim() ? ' on' : ''}" data-wtag="${esc(c.id)}">${esc(c.key ? t(c.key) : c.label || c.id)}</button>`,
    ).join('');
  }
}

function renderWardrobeCatalog() {
  renderWardrobeCategories();
  const grid = $('wardGrid');
  if (!grid) return;

  if (wardTab === 'saved') {
    const q = wardQuery.trim().toLowerCase();
    const skins = (wardState?.custom_skins || []).filter((s) => !q || s.name.toLowerCase().includes(q));
    const capes = (wardState?.custom_capes || []).filter((c) => !q || c.name.toLowerCase().includes(q));

    if (!skins.length && !capes.length) {
      grid.innerHTML = `<div class="lib2-empty" style="grid-column:1/-1">${icon('shirt', 36)}<b>${esc(t('ward_saved_empty_t'))}</b><span>${esc(t('ward_saved_empty_d'))}</span></div>`;
      return;
    }

    const skinCards = skins
      .map((it) => {
        const on = wardState?.skin_id === it.id;
        const mod: SkinModel = it.model === 'slim' ? 'slim' : 'classic';
        return `<div class="ward-card${on ? ' on' : ''}" data-wlocal-skin="${esc(it.id)}" data-wskin-url="${esc(it.data_url)}" data-wskin-model="${mod}" data-wskin-name="${esc(it.name)}" tabindex="0" role="button">
          <button type="button" class="ward-card-del" data-wdel="skin:${esc(it.id)}" title="${esc(t('confirm_delete'))}">×</button>
          <span class="ward-card-art"><img class="pixel" data-portrait-src="${esc(it.data_url)}" data-portrait-model="${mod}" alt="${esc(it.name)}"></span>
          <span class="ward-card-name">${esc(it.name)}</span>
          <span class="ward-card-tag">${on ? esc(t('ward_equipped')) : `${esc(t('label_skin'))} · ${esc(mod === 'slim' ? t('ward_slim') : t('ward_classic'))}`}</span>
        </div>`;
      })
      .join('');

    const capeCards = capes
      .map((it) => {
        const on = wardState?.cape_id === it.id;
        return `<div class="ward-card${on ? ' on' : ''}" data-wlocal-cape="${esc(it.id)}" data-wcape-url="${esc(it.data_url)}" data-wcape-name="${esc(it.name)}" tabindex="0" role="button">
          <button type="button" class="ward-card-del" data-wdel="cape:${esc(it.id)}" title="${esc(t('confirm_delete'))}">×</button>
          <span class="ward-card-art"><img class="pixel" data-cape-src="${esc(it.data_url)}" alt="${esc(it.name)}"></span>
          <span class="ward-card-name">${esc(it.name)}</span>
          <span class="ward-card-tag">${on ? esc(t('ward_equipped')) : esc(t('label_cape'))}</span>
        </div>`;
      })
      .join('');

    grid.innerHTML = skinCards + capeCards;
    hydrateLocalPortraits(grid);
    return;
  }

  if (wardTab === 'skins') {
    if (wardLoading && !wardOnlineSkins.length) {
      grid.innerHTML = Array.from(
        { length: 10 },
        () => `<div class="ward-card"><span class="ward-card-art"><span class="spinner"></span></span><span class="ward-card-name">${esc(t('setup_preparing'))}</span></div>`,
      ).join('');
      return;
    }
    if (!wardOnlineSkins.length) {
      grid.innerHTML = `<div class="lib2-empty" style="grid-column:1/-1">${icon('shirt', 36)}<b>${esc(t('ward_empty_t'))}</b><span>${esc(t('ward_empty_d'))}</span></div>`;
      return;
    }

    const cards = wardOnlineSkins
      .map((it) => {
        const eqId = `online-${it.id}`;
        const on = wardState?.skin_id === eqId;
        const busy = wardEquippingId === eqId;
        const safePrev = safeImgUrl(it.preview_url, true);
        return `<div class="ward-card${on ? ' on' : ''}${busy ? ' busy' : ''}" data-ronline-skin="${esc(it.id)}" data-rname="${esc(it.name)}" data-rmodel="${esc(it.model)}" tabindex="0" role="button">
          <span class="ward-card-art">${safePrev ? `<img src="${esc(safePrev)}" alt="${esc(it.name)}" loading="lazy">` : icon('shirt', 26)}</span>
          <span class="ward-card-name">${esc(it.name)}</span>
          <span class="ward-card-tag">${busy ? '…' : on ? esc(t('ward_equipped')) : `${fmtDownloads(it.uses)} · ${esc(it.model === 'slim' ? t('ward_slim') : t('ward_classic'))}`}</span>
        </div>`;
      })
      .join('');

    const more = wardSkinsMore
      ? `<div class="ward-more-row"><button type="button" class="btn-ghost btn-sm" id="wardLoadMore" ${wardLoading ? 'disabled' : ''}>${wardLoading ? esc(t('setup_preparing')) : esc(t('disc_load_more'))}</button></div>`
      : '';
    grid.innerHTML = cards + more;
    $('wardLoadMore')?.addEventListener('click', () => void fetchOnlineWardrobe(false));
    return;
  }

  // Capes tab
  if (wardLoading && !wardOnlineCapes.length) {
    grid.innerHTML = Array.from(
      { length: 8 },
      () => `<div class="ward-card"><span class="ward-card-art"><span class="spinner"></span></span><span class="ward-card-name">${esc(t('setup_preparing'))}</span></div>`,
    ).join('');
    return;
  }

  const noneOn = !wardState?.cape_data_url;
  const noneTile = !wardQuery.trim()
    ? `<div class="ward-card${noneOn ? ' on' : ''}" data-wcape-none="1" tabindex="0" role="button">
        <span class="ward-card-art">${icon('close', 26)}</span>
        <span class="ward-card-name">${esc(t('ward_no_cape'))}</span>
        <span class="ward-card-tag">${noneOn ? esc(t('ward_equipped')) : esc(t('ward_rm_cape_tip'))}</span>
      </div>`
    : '';

  const capeCards = wardOnlineCapes
    .map((it) => {
      const eqId = `online-${it.id}`;
      const on = wardState?.cape_id === eqId;
      const busy = wardEquippingId === eqId;
      const safePrev = safeImgUrl(it.preview_url, true);
      return `<div class="ward-card${on ? ' on' : ''}${busy ? ' busy' : ''}" data-ronline-cape="${esc(it.id)}" data-rname="${esc(it.name)}" tabindex="0" role="button">
        <span class="ward-card-art">${safePrev ? `<img src="${esc(safePrev)}" alt="${esc(it.name)}" loading="lazy">` : icon('shirt', 26)}</span>
        <span class="ward-card-name">${esc(it.name)}</span>
        <span class="ward-card-tag">${busy ? '…' : on ? esc(t('ward_equipped')) : `${fmtDownloads(it.uses)}`}</span>
      </div>`;
    })
    .join('');

  const more = wardCapesMore
    ? `<div class="ward-more-row"><button type="button" class="btn-ghost btn-sm" id="wardLoadMore" ${wardLoading ? 'disabled' : ''}>${wardLoading ? esc(t('setup_preparing')) : esc(t('disc_load_more'))}</button></div>`
    : '';

  grid.innerHTML = noneTile + capeCards + more;
  hydrateLocalPortraits(grid);
  $('wardLoadMore')?.addEventListener('click', () => void fetchOnlineWardrobe(false));
}

function hydrateLocalPortraits(grid: HTMLElement) {
  grid.querySelectorAll<HTMLImageElement>('img[data-portrait-src]').forEach((img) => {
    const src = img.dataset.portraitSrc || '';
    const mod = (img.dataset.portraitModel as SkinModel) || 'classic';
    void renderSkinPortrait(src, mod).then((out) => {
      if (out) img.src = out;
    });
  });
  grid.querySelectorAll<HTMLImageElement>('img[data-cape-src]').forEach((img) => {
    const src = img.dataset.capeSrc || '';
    void renderCapeBanner(src).then((out) => {
      if (out) img.src = out;
    });
  });
}

document.querySelectorAll<HTMLButtonElement>('#wardTabs .lc-tab').forEach((b) =>
  b.addEventListener('click', () => {
    const next = b.dataset.wtab;
    wardTab = next === 'capes' ? 'capes' : next === 'saved' ? 'saved' : 'skins';
    document.querySelectorAll<HTMLButtonElement>('#wardTabs .lc-tab').forEach((x) => {
      const on = x === b;
      x.classList.toggle('active', on);
      x.setAttribute('aria-selected', String(on));
    });
    wardrobeViewer?.flipBack(wardTab === 'capes');
    $('wardViewFront')?.classList.toggle('active', wardTab !== 'capes');
    $('wardViewBack')?.classList.toggle('active', wardTab === 'capes');
    if (wardTab === 'skins') {
      wardTag = 'popular';
      if (!wardLoadedSkinsOnce || wardQuery.trim()) void fetchOnlineWardrobe(true);
      else renderWardrobeCatalog();
    } else if (wardTab === 'capes') {
      wardTag = 'official';
      if (!wardLoadedCapesOnce || wardQuery.trim()) void fetchOnlineWardrobe(true);
      else renderWardrobeCatalog();
    } else {
      renderWardrobeCatalog();
    }
  }),
);

$('wardCatChips')?.addEventListener('click', (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-wtag]');
  if (!b) return;
  wardTag = b.dataset.wtag || 'popular';
  wardQuery = '';
  const si = $<HTMLInputElement>('wardSearch');
  if (si) si.value = '';
  void fetchOnlineWardrobe(true);
});

$('wardSearch')?.addEventListener('input', (e) => {
  wardQuery = (e.target as HTMLInputElement).value || '';
  if (wardTab === 'saved') {
    renderWardrobeCatalog();
    return;
  }
  window.clearTimeout(wardDebounce);
  wardDebounce = window.setTimeout(() => void fetchOnlineWardrobe(true), 300);
});

$('wardViewFront')?.addEventListener('click', () => {
  wardrobeViewer?.flipBack(false);
  $('wardViewFront')?.classList.add('active');
  $('wardViewBack')?.classList.remove('active');
});
$('wardViewBack')?.addEventListener('click', () => {
  wardrobeViewer?.flipBack(true);
  $('wardViewBack')?.classList.add('active');
  $('wardViewFront')?.classList.remove('active');
});
$('wardWalkToggle')?.addEventListener('click', () => {
  wardWalking = !wardWalking;
  $('wardWalkToggle')?.classList.toggle('active', wardWalking);
  wardrobeViewer?.setWalk(wardWalking);
});
$('wardAutoRotate')?.addEventListener('click', () => {
  wardAutoRotate = !wardAutoRotate;
  const btn = $('wardAutoRotate');
  btn?.classList.toggle('active', wardAutoRotate);
  btn?.setAttribute('aria-pressed', String(wardAutoRotate));
  wardrobeViewer?.setAutoRotate(wardAutoRotate);
});
$('wardResetView')?.addEventListener('click', () => {
  wardrobeViewer?.resetView();
  $('wardViewFront')?.classList.add('active');
  $('wardViewBack')?.classList.remove('active');
});

bindSeg('wardModelSeg', 'wmodel', (v) => {
  const a = activeAccount();
  const model: SkinModel = v === 'slim' ? 'slim' : 'classic';
  wardrobeViewer?.setModel(model);
  markSeg('wardModelSeg', 'wmodel', model);
  if (!a) return;
  void invoke<WardrobeState>('set_skin_model', { name: a.name, model })
    .then(applyWardrobeState)
    .catch((e) => toast(String(e), true));
});

const wardAccDd = $('wardAccDd'), wardAccBtn = $('wardAccBtn'), wardAccMenu = $('wardAccMenu');
function closeWardAcc() {
  wardAccDd?.classList.remove('open');
  wardAccMenu?.classList.remove('open');
  wardAccBtn?.setAttribute('aria-expanded', 'false');
}
wardAccBtn?.addEventListener('click', (e) => {
  e.stopPropagation();
  const open = !wardAccMenu?.classList.contains('open');
  wardAccDd?.classList.toggle('open', open);
  wardAccMenu?.classList.toggle('open', open);
  wardAccBtn.setAttribute('aria-expanded', String(open));
});
$('wardAccList')?.addEventListener('click', (e) => {
  if ((e.target as HTMLElement).closest('button[data-wacc-add]')) {
    closeWardAcc();
    goPage('account');
    return;
  }
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-waid]');
  if (!b) return;
  closeWardAcc();
  void invoke('set_active_account', { id: b.dataset.waid })
    .then(refreshAccounts)
    .then(refreshWardrobe)
    .catch((err) => toast(String(err), true));
});
document.addEventListener('click', (e) => {
  if (!wardAccDd?.contains(e.target as Node)) closeWardAcc();
});

async function uploadWardrobeSkin() {
  const a = activeAccount();
  if (!a) {
    goPage('account');
    toast(t('hint_need_acc'), true);
    return;
  }
  try {
    const tex = await invoke<string | null>('upload_skin', { name: a.name });
    if (!tex) return;
    headCache.delete(a.id);
    await Promise.all([paintHeads(), renderAccList(), refreshWardrobe()]);
    toast(tf('ward_skin_updated', { name: a.name }));
  } catch (e) {
    toast(String(e), true);
  }
}

async function uploadWardrobeCape() {
  const a = activeAccount();
  if (!a) {
    goPage('account');
    toast(t('hint_need_acc'), true);
    return;
  }
  try {
    const st = await invoke<WardrobeState | null>('upload_cape', { name: a.name });
    if (!st) return;
    applyWardrobeState(st);
    toast(tf('ward_cape_updated', { name: a.name }));
  } catch (e) {
    toast(String(e), true);
  }
}

$('wardUploadActive')?.addEventListener('click', () => {
  if (wardTab === 'capes') void uploadWardrobeCape();
  else void uploadWardrobeSkin();
});

$('wardRmSkin')?.addEventListener('click', () => {
  const a = activeAccount();
  if (!a) return;
  void invoke<boolean>('remove_skin', { name: a.name })
    .then(async () => {
      headCache.delete(a.id);
      await Promise.all([paintHeads(), renderAccList(), refreshWardrobe()]);
      toast(tf('ward_skin_reset', { name: a.name }));
    })
    .catch((e) => toast(String(e), true));
});

$('wardRmCape')?.addEventListener('click', () => {
  const a = activeAccount();
  if (!a) return;
  void invoke<boolean>('remove_cape', { name: a.name })
    .then(async () => {
      await refreshWardrobe();
      toast(tf('ward_cape_removed', { name: a.name }));
    })
    .catch((e) => toast(String(e), true));
});

const runWardSearch = () => {
  window.clearTimeout(wardDebounce);
  wardQuery = ($<HTMLInputElement>('wardSearch')?.value || '').trim();
  if (wardTab === 'saved') {
    renderWardrobeCatalog();
    return;
  }
  void fetchOnlineWardrobe(true);
};

$('wardSearch')?.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') {
    e.preventDefault();
    runWardSearch();
  }
});

$('wardSearchBtn')?.addEventListener('click', () => {
  runWardSearch();
});

$('wardGrid')?.addEventListener('click', (e) => {
  const tEl = e.target as HTMLElement;
  const delBtn = tEl.closest<HTMLButtonElement>('button[data-wdel]');
  if (delBtn) {
    e.stopPropagation();
    const [kind, id] = (delBtn.dataset.wdel || '').split(':');
    if (!id) return;
    void invoke<boolean>('delete_wardrobe_item', { kind, id })
      .then(() => refreshWardrobe())
      .catch((err) => toast(String(err), true));
    return;
  }

  const a = activeAccount();
  if (!a) {
    goPage('account');
    toast(t('hint_need_acc'), true);
    return;
  }

  if (tEl.closest('[data-wcape-none]')) {
    void invoke<boolean>('remove_cape', { name: a.name })
      .then(() => refreshWardrobe())
      .catch((err) => toast(String(err), true));
    return;
  }

  const onlineSkin = tEl.closest<HTMLElement>('[data-ronline-skin]');
  if (onlineSkin) {
    const hash = onlineSkin.dataset.ronlineSkin || '';
    const label = onlineSkin.dataset.rname || 'Skin';
    const model = onlineSkin.dataset.rmodel || 'classic';
    if (!hash || wardEquippingId) return;
    wardEquippingId = `online-${hash}`;
    renderWardrobeCatalog();
    void invoke<WardrobeState>('equip_online_texture', {
      name: a.name,
      kind: 'skin',
      hash,
      label,
      model,
    })
      .then(async (st) => {
        wardEquippingId = '';
        headCache.delete(a.id);
        applyWardrobeState(st);
        await Promise.all([paintHeads(), renderAccList()]);
        toast(tf('ward_equipped_toast', { name: label }));
      })
      .catch((err) => {
        wardEquippingId = '';
        renderWardrobeCatalog();
        toast(String(err), true);
      });
    return;
  }

  const onlineCape = tEl.closest<HTMLElement>('[data-ronline-cape]');
  if (onlineCape) {
    const hash = onlineCape.dataset.ronlineCape || '';
    const label = onlineCape.dataset.rname || 'Cape';
    if (!hash || wardEquippingId) return;
    wardEquippingId = `online-${hash}`;
    renderWardrobeCatalog();
    void invoke<WardrobeState>('equip_online_texture', {
      name: a.name,
      kind: 'cape',
      hash,
      label,
      model: null,
    })
      .then((st) => {
        wardEquippingId = '';
        applyWardrobeState(st);
        toast(tf('ward_equipped_toast', { name: label }));
      })
      .catch((err) => {
        wardEquippingId = '';
        renderWardrobeCatalog();
        toast(String(err), true);
      });
    return;
  }

  const localSkin = tEl.closest<HTMLElement>('[data-wlocal-skin]');
  if (localSkin) {
    const id = localSkin.dataset.wlocalSkin || '';
    const url = localSkin.dataset.wskinUrl || '';
    const model = localSkin.dataset.wskinModel || 'classic';
    const label = localSkin.dataset.wskinName || id;
    void urlToBase64(url)
      .then((b64) =>
        invoke<WardrobeState>('set_skin_data', {
          name: a.name,
          dataB64: b64,
          label,
          presetId: id,
          model,
          saveToLibrary: false,
        }),
      )
      .then(async (st) => {
        headCache.delete(a.id);
        applyWardrobeState(st);
        await Promise.all([paintHeads(), renderAccList()]);
        toast(tf('ward_equipped_toast', { name: label }));
      })
      .catch((err) => toast(String(err), true));
    return;
  }

  const localCape = tEl.closest<HTMLElement>('[data-wlocal-cape]');
  if (localCape) {
    const id = localCape.dataset.wlocalCape || '';
    const url = localCape.dataset.wcapeUrl || '';
    const label = localCape.dataset.wcapeName || id;
    void urlToBase64(url)
      .then((b64) =>
        invoke<WardrobeState>('set_cape_data', {
          name: a.name,
          dataB64: b64,
          label,
          presetId: id,
          saveToLibrary: false,
        }),
      )
      .then((st) => {
        applyWardrobeState(st);
        toast(tf('ward_equipped_toast', { name: label }));
      })
      .catch((err) => toast(String(err), true));
  }
});

/* ================= WALLPAPER STUDIO (Presets + Custom Upload) ================= */
interface CustomWallpaperMeta {
  id: string;
  name: string;
  ext: string;
  mime: string;
  added_at: number;
}

let customWallpapers: CustomWallpaperMeta[] = [];
const customWpDataCache = new Map<string, string>();

async function ensureCustomWallpaperBlobUrl(id: string): Promise<string | null> {
  const hit = customWpDataCache.get(id);
  if (hit) return hit;
  try {
    const dataUrl = await invoke<string>('get_custom_wallpaper_data', { id });
    customWpDataCache.set(id, dataUrl);
    return dataUrl;
  } catch {
    return null;
  }
}

async function syncActiveCustomWallpaper() {
  if (theme.wallpaper.startsWith('custom:')) {
    const id = theme.wallpaper.slice('custom:'.length);
    const url = await ensureCustomWallpaperBlobUrl(id);
    setCustomWallpaperUrl(url);
    applyTheme(theme);
  } else {
    setCustomWallpaperUrl(null);
  }
}

let customWpAllLoaded = false;
async function loadCustomWallpapers() {
  if (!hasTauri) return;
  try {
    customWallpapers = await invoke<CustomWallpaperMeta[]>('list_custom_wallpapers');
    await syncActiveCustomWallpaper();
    renderWallpaperGrid();
  } catch {
    /* ignore */
  }
}
async function ensureAllCustomWallpapersLoaded() {
  if (!hasTauri || customWpAllLoaded) return;
  customWpAllLoaded = true;
  try {
    await Promise.all(customWallpapers.map((w) => ensureCustomWallpaperBlobUrl(w.id)));
    renderWallpaperGrid(true);
  } catch {
    /* ignore */
  }
}

function renderWallpaperGrid(force = false) {
  const grid = $('wpGrid');
  if (!grid) return;
  const appearanceActive =
    !!$('page-settings')?.classList.contains('active') &&
    !!document.querySelector('.set-pane[data-pane="look"]')?.classList.contains('active');
  if (!force && !appearanceActive) return;

  const customHtml = customWallpapers
    .map((w) => {
      const key = `custom:${w.id}`;
      const sel = theme.wallpaper === key;
      const src = customWpDataCache.get(w.id) || '';
      return `<div class="wp-tile${sel ? ' sel' : ''}" data-wp="${esc(key)}" tabindex="0" role="button">
        <button type="button" class="wp-del" data-wp-del="${esc(w.id)}" title="${esc(t('set_wp_del_tip'))}">×</button>
        <span class="wp-thumb">${src ? `<img src="${esc(src)}" alt="${esc(w.name)}" loading="lazy" decoding="async">` : `<span>${esc(t('setup_preparing'))}</span>`}</span>
        <span class="wp-name">${esc(w.name)}</span>
      </div>`;
    })
    .join('');

  const presetHtml = WALLPAPER_PRESETS.map((w) => {
    const key = `preset:${w.id}`;
    const sel = theme.wallpaper === key;
    return `<button type="button" class="wp-tile${sel ? ' sel' : ''}" data-wp="${esc(key)}">
      <span class="wp-thumb"><img src="${esc(w.url)}" alt="${esc(w.name)}" loading="lazy" decoding="async"></span>
      <span class="wp-name">${esc(w.name)}</span>
    </button>`;
  }).join('');

  grid.innerHTML = customHtml + presetHtml;
}

$('wpGrid')?.addEventListener('click', (e) => {
  const tEl = e.target as HTMLElement;
  const del = tEl.closest<HTMLButtonElement>('button[data-wp-del]');
  if (del) {
    e.stopPropagation();
    const id = del.dataset.wpDel || '';
    void invoke<boolean>('delete_custom_wallpaper', { id })
      .then(async () => {
        customWpDataCache.delete(id);
        if (theme.wallpaper === `custom:${id}`) {
          setTheme({ wallpaper: 'preset:overworld-dawn', backdrop: 'minecraft' }, true);
        }
        await loadCustomWallpapers();
        toast(t('set_wp_removed'));
      })
      .catch((err) => toast(String(err), true));
    return;
  }
  const tile = tEl.closest<HTMLElement>('[data-wp]');
  if (!tile) return;
  const wp = tile.dataset.wp || 'preset:overworld-dawn';
  void (async () => {
    if (wp.startsWith('custom:')) {
      const url = await ensureCustomWallpaperBlobUrl(wp.slice('custom:'.length));
      setCustomWallpaperUrl(url);
    } else {
      setCustomWallpaperUrl(null);
    }
    setTheme({ wallpaper: wp, backdrop: wp === 'none' ? 'none' : 'minecraft' }, true);
    saveThemeNow();
  })();
});

$('wpMinimalBtn')?.addEventListener('click', () => {
  const next = theme.wallpaper === 'none' ? 'preset:overworld-dawn' : 'none';
  setCustomWallpaperUrl(null);
  setTheme({ wallpaper: next, backdrop: next === 'none' ? 'none' : 'minecraft' }, true);
  saveThemeNow();
});

$('wpUploadBtn')?.addEventListener('click', () => {
  void invoke<CustomWallpaperMeta | null>('upload_custom_wallpaper')
    .then(async (meta) => {
      if (!meta) return;
      await loadCustomWallpapers();
      const url = await ensureCustomWallpaperBlobUrl(meta.id);
      setCustomWallpaperUrl(url);
      setTheme({ wallpaper: `custom:${meta.id}`, backdrop: 'minecraft' }, true);
      saveThemeNow();
      toast(tf('set_wp_applied', { name: meta.name }));
    })
    .catch((err) => toast(String(err), true));
});

/* ================= BOOTSTRAP (runs after all state & listeners are initialized) ================= */
renderAppearance();
syncHidden();
LIB_TYPES.forEach((tType) => void refreshLib(tType));
void init();
const pollRunning = () => {
  if (document.hidden) return;
  void invoke<boolean>('minecraft_running')
    .then((r) => {
      if (r !== running) {
        running = r;
        renderHero();
        $('statusText').textContent = r ? t('hint_running') : t('status_ready');
      }
    })
    .catch(() => {});
};
setInterval(pollRunning, 10000);
window.addEventListener('focus', pollRunning);
