import { Bookmark, ChevronRight, Clock3, FolderOpen, Headphones, Home as House, LibraryBig, Radio, Search, Settings2, X } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { version } from '../../package.json'
import { Catalog, Home } from '../components/catalog'
import { Details } from '../components/details'
import { Cinema } from '../components/player'
import { HistoryList, Preferences, Sources, Studios } from '../components/utility'
import { Button } from '../components/ui/button'
import { episodeKey, episodes, mergeCatalog, reel, reelEpisode } from '../domain/catalog'
import type { Anime, History, LibraryStatus, PlayIntent, Settings, Snapshot } from '../domain/types'
import { api, desktop, initialSettings, message } from '../services/native'

const navigation = [
  ['home','Главная',House],['catalog','Каталог',LibraryBig],['studios','Студии',Headphones],
  ['library','Моя библиотека',Bookmark],['history','История',Clock3],['settings','Настройки',Settings2],['sources','Источники',Radio],
] as const
type Page=typeof navigation[number][0]|'anime'|'studio'
const local:Snapshot={mode:'local',items:[],sources:[]}

export function App() {
  const [page,setPage]=useState<Page>('home'),[returnPage,setReturnPage]=useState<Page>('home')
  const [titleId,setTitleId]=useState(''),[studio,setStudio]=useState(''),[query,setQuery]=useState('')
  const [intent,setIntent]=useState<PlayIntent>(),[session,setSession]=useState(0)
  const [history,setHistory]=useState<History[]>([]),[library,setLibrary]=useState<Record<string,LibraryStatus>>({})
  const [settings,setSettings]=useState(initialSettings),[snapshot,setSnapshot]=useState(local),[loading,setLoading]=useState(false)
  const [toast,setToast]=useState('')
  const refreshId=useRef(0)
  const search=useRef<HTMLInputElement>(null)
  const items=useMemo(()=>mergeCatalog(snapshot.items),[snapshot.items])
  const selected=items.find(a=>a.id===titleId)
  const refresh=useCallback(async()=>{
    const id=++refreshId.current
    setLoading(true)
    try {
      const next=await api.snapshot()
      if(id===refreshId.current) {
        setSnapshot(next)
        if(next.warning)setToast(next.warning)
      }
    } catch(e) {
      if(id===refreshId.current)setToast(message(e))
    } finally {
      if(id===refreshId.current)setLoading(false)
    }
  },[])
  const personal=useCallback(async()=>{
    const [h,l]=await Promise.allSettled([api.history(),api.library()])
    if(h.status==='fulfilled')setHistory(h.value)
    if(l.status==='fulfilled')setLibrary(Object.fromEntries(l.value.map(x=>[x.id,x.status])))
    if(h.status==='rejected'||l.status==='rejected')setToast('Не удалось прочитать часть локального профиля.')
  },[])
  useEffect(()=>{void api.settings().then(setSettings).catch(e=>setToast(message(e)));void refresh();void personal()},[refresh,personal])
  useEffect(()=>{if(toast){const id=setTimeout(()=>setToast(''),6500);return ()=>clearTimeout(id)}},[toast])
  useEffect(()=>{function key(e:KeyboardEvent){if((e.ctrlKey||e.metaKey)&&e.code==='KeyK'&&!intent){e.preventDefault();search.current?.focus()}}window.addEventListener('keydown',key);return ()=>window.removeEventListener('keydown',key)},[intent])

  function go(target:Page, keepQuery=false) {
    if(!keepQuery)setQuery('')
    setPage(target)
    window.scrollTo(0,0)
  }
  function details(anime:Anime) {setReturnPage(page);setTitleId(anime.id);go('anime',true)}
  const play=useCallback((p:PlayIntent)=>{setSession(n=>n+1);setIntent(p);window.scrollTo(0,0)},[])
  const playReel=()=>{const anime=items.find(a=>a.id===reel.id)||reel;const ep=episodes(anime).find(e=>e.media.some(m=>m.url==='engawa:reel'))||reelEpisode;const option=ep.media.find(m=>m.url==='engawa:reel')||reelEpisode.media[0];play({key:episodeKey(anime,ep),title:anime.title,media:option.url,anime,episode:ep,option})}
  function resume(h:History) {
    for(const a of items){const ep=episodes(a).find(e=>episodeKey(a,e)===h.key);if(ep){const option=ep.media.find(m=>m.url===h.media)||ep.media[0];if(option){play({key:h.key,title:h.title,media:option.url,anime:a,episode:ep,option,restart:h.completed});return}}}
    play({key:h.key,title:h.title,media:h.media,restart:h.completed})
  }
  async function closePlayer() {
    try{await api.stop()}catch(e){setToast(message(e))}
    setIntent(undefined)
    await personal()
  }
  async function pickFile() {
    if(!desktop){setToast('Для выбора файла откройте Windows-приложение Engawa.');return}
    try{const path=await api.file();if(typeof path==='string')play({key:'local:'+path.toLocaleLowerCase('ru'),title:path.split(/[/\\]/).pop()||path,media:path})}
    catch(e){setToast(message(e))}
  }
  async function saveSettings(value:Settings) {
    try{await api.saveSettings(value);setSettings(await api.settings());setToast('Настройки сохранены.');await refresh()}catch(e){setToast(message(e))}
  }
  return <>
    {intent?<Cinema key={session} intent={intent} autoplay={settings.autoplay} onPlay={play} onClose={()=>void closePlayer()}/>:<div className="app-shell">
      <aside className="sidebar">
        <button className="brand" onClick={()=>go('home')} aria-label="Engawa — главная">
          <span className="brand-mark"><svg viewBox="0 0 40 40" width="30" aria-hidden="true"><circle cx="20" cy="20" r="15" fill="none" stroke="currentColor" strokeWidth="1.3"/><path d="m10 21 10-7 10 7M12 27h16m-11-8v5m6-5v5" stroke="currentColor" strokeWidth="1.65" strokeLinecap="round" strokeLinejoin="round" fill="none"/></svg></span>
          <span><strong>engawa<span>.</span></strong><small>АНИМЕ-КИНОТЕАТР</small></span>
        </button>
        <nav aria-label="Разделы">
          <p className="nav-caption">КИНОТЕКА</p>
          {navigation.slice(0,3).map(([id,name,Icon])=><button key={id} title={name} aria-label={name} aria-current={page===id?'page':undefined} onClick={()=>go(id)} className={page===id||id==='studios'&&page==='studio'?'selected':''}><Icon size={19}/><span>{name}</span>{page===id&&<ChevronRight className="nav-end" size={15}/>}</button>)}
          <p className="nav-caption">ПРОФИЛЬ</p>
          {navigation.slice(3).map(([id,name,Icon])=><button key={id} title={name} aria-label={name} aria-current={page===id?'page':undefined} onClick={()=>go(id)} className={page===id?'selected':''}><Icon size={19}/><span>{name}</span>{page===id&&<ChevronRight className="nav-end" size={15}/>}</button>)}
        </nav>
        <div className="sidebar-bottom"><span className={'connection-dot '+snapshot.mode}/><div><strong>{snapshot.mode==='online'?'Сервер подключён':snapshot.mode==='cached'?'Кэш каталога':'Локальный режим'}</strong><small>ENGAWA / {version}</small></div></div>
      </aside>
      <div className="main-area">
        <header className="topbar"><div className="search"><Search size={19}/><input ref={search} value={query} aria-label="Поиск аниме" placeholder="Найти аниме…" onChange={e=>{setQuery(e.target.value);go('catalog',true)}}/>{query?<button aria-label="Очистить поиск" onClick={()=>{setQuery('');search.current?.focus()}}><X size={16}/></button>:<kbd>Ctrl K</kbd>}</div>
          <Button onClick={()=>void pickFile()} variant="secondary"><FolderOpen size={18}/> Открыть файл</Button>
        </header>
        <main className="content" id="content">
          {page==='home'&&<Home items={items} history={history} onSelect={details} onPlay={playReel} onResume={resume} onCatalog={()=>go('catalog')}/>}
          {(page==='catalog'||page==='library'||page==='studio')&&<Catalog key={page+studio} items={items} query={query} onSelect={details} library={page==='library'?library:undefined} studio={page==='studio'?studio:undefined}/>}
          {page==='anime'&&selected&&<Details key={selected.id} anime={selected} status={library[selected.id]} onBack={()=>go(returnPage,true)} onPlay={play}
            onSave={value=>void api.saveLibrary(selected.id,value).then(personal).catch(e=>setToast(message(e)))}/>}
          {page==='studios'&&<Studios items={items} onSelect={name=>{setStudio(name);go('studio')}}/>}
          {page==='history'&&<HistoryList items={history} onResume={resume} onForget={h=>void api.forget(h.key).then(personal).catch(e=>setToast(message(e)))}/>}
          {page==='settings'&&<Preferences key={JSON.stringify(settings)} settings={settings} onSave={v=>void saveSettings(v)} onUrl={media=>play({key:'url:'+media,title:'Сетевой поток',media})}/>}
          {page==='sources'&&<Sources snapshot={snapshot} loading={loading} onRefresh={()=>void refresh()}/>}
        </main>
        <footer className="foot"><span>ENGAWA · 縁側</span><span>Личный аниме-кинотеатр</span></footer>
      </div>
    </div>}
    {toast&&<div className="toast" role="status">{toast}<Button size="icon" variant="ghost" aria-label="Закрыть уведомление" onClick={()=>setToast('')}><X size={17}/></Button></div>}
  </>
}
