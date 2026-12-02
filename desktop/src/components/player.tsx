import { ArrowLeft, AudioLines, Captions, FastForward, Film, Maximize, Minimize, Pause, Play, RotateCcw, SkipForward, Volume2, VolumeX } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { episodeKey, episodes, timeLabel } from '../domain/catalog'
import type { Media, Playback, PlayIntent } from '../domain/types'
import { api, desktop, message } from '../services/native'
import { Button } from './ui/button'

export function Cinema({intent,autoplay,onClose,onPlay}:{intent:PlayIntent;autoplay:boolean;onClose:()=>void;onPlay:(p:PlayIntent)=>void}) {
  const [state,setState]=useState<Playback>()
  const [error,setError]=useState('')
  const [notice,setNotice]=useState('')
  const [full,setFull]=useState(false)
  useEffect(()=>{if(desktop)void api.isFullscreen().then(setFull).catch(()=>undefined)},[])
  const [obscured,setObscured]=useState(false)
  const [seek,setSeek]=useState<number>()
  const [volume,setVolume]=useState<number>()
  const surface=useRef<HTMLDivElement>(null)
  const onPlayRef=useRef(onPlay)
  onPlayRef.current=onPlay
  const list=intent.anime?episodes(intent.anime):[]
  const index=list.findIndex(e=>e.id===intent.episode?.id)
  const next=index>=0?list[index+1]:undefined
  const nextOption=next?.media.find(m=>m.studio===intent.option?.studio&&m.source===intent.option?.source)||next?.media.find(m=>m.studio===intent.option?.studio)||next?.media[0]
  const goNext=useCallback(()=>{
    if(!next||!nextOption||!intent.anime)return
    onPlayRef.current({key:episodeKey(intent.anime,next),title:intent.anime.title+' · Серия '+next.number,media:nextOption.url,anime:intent.anime,episode:next,option:nextOption})
  },[next,nextOption,intent.anime])

  useEffect(()=>{
    if(!desktop){setError('Плеер доступен в Windows-приложении Engawa.');return}
    let cancelled=false
    let failures=0
    let timer:ReturnType<typeof setTimeout>|undefined
    async function poll(){
      try {
        const value=await api.status()
        if(cancelled)return
        failures=0
        if(value.key===intent.key){
          setState(value)
          if(value.phase==='ended'||value.phase==='error')return
        }
        timer=setTimeout(poll,350)
      } catch(e) {
        if(cancelled)return
        if(++failures>=3)setError(message(e))
        else timer=setTimeout(poll,500)
      }
    }
    api.play(intent).then(()=>{if(!cancelled)void poll()}).catch(e=>{if(!cancelled)setError(message(e))})
    return ()=>{cancelled=true;clearTimeout(timer)}
  },[intent])

  useEffect(()=>{if(state?.phase==='ended'&&autoplay&&nextOption){const id=setTimeout(goNext,1400);return ()=>clearTimeout(id)}},[state?.phase,autoplay,nextOption,goNext])
  const ready=state?.phase==='ready'&&!error
  useEffect(()=>{
    if(!desktop)return
    const element=surface.current
    if(!ready||!element||obscured){void api.surface(null).catch(()=>undefined);return}
    function align(){
      if(!element)return
      const r=element.getBoundingClientRect()
      const y=Math.max(0,r.y), h=Math.min(r.bottom,innerHeight)-y
      void api.surface(h<30?null:{x:r.x,y,width:r.width,height:h,scale:devicePixelRatio}).catch(e=>setError(message(e)))
    }
    const observer=new ResizeObserver(align)
    observer.observe(element)
    window.addEventListener('resize',align)
    window.addEventListener('scroll',align,true)
    align()
    return ()=>{observer.disconnect();window.removeEventListener('resize',align);window.removeEventListener('scroll',align,true);void api.surface(null).catch(()=>undefined)}
  },[ready,full,obscured])

  const control=useCallback(async(action:string,value?:unknown)=>{try{await api.control(action,value);setNotice('')}catch(e){setNotice(message(e))}},[])
  const toggleFull=useCallback(async()=>{try{await api.fullscreen(!full);setFull(!full)}catch(e){setNotice(message(e))}},[full])
  useEffect(()=>{
    function shortcut(e:KeyboardEvent){
      if(e.key==='Escape'&&full){e.preventDefault();void toggleFull();return}
      if(!ready||e.ctrlKey||e.altKey||e.metaKey||(e.target instanceof HTMLElement&&['INPUT','BUTTON','SELECT','TEXTAREA'].includes(e.target.tagName)))return
      if(e.code==='Space'){e.preventDefault();void control('pause')}
      if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();void control('skip',e.key==='ArrowLeft'?-10:10)}
      if(e.code==='KeyF'){e.preventDefault();void toggleFull()}
    }
    document.addEventListener('keydown',shortcut)
    return ()=>document.removeEventListener('keydown',shortcut)
  },[ready,control,toggleFull,full])

  async function addSubtitles(){
    try{setObscured(true);await api.surface(null);const path=await api.subtitles();if(typeof path==='string')await control('subtitle_file',path)}
    catch(e){setNotice(message(e))}
    finally{setObscured(false)}
  }
  async function close(){
    if(full)await api.fullscreen(false).catch(()=>undefined)
    onClose()
  }
  function swap(option:Media){
    if(option.id!==intent.option?.id)onPlayRef.current({...intent,option,media:option.url,restart:false})
  }
  const failure=error||state?.error
  const ended=state?.phase==='ended'
  const options=intent.episode?.media??[]
  const studios=[...new Set(options.map(m=>m.studio))]
  const matching=options.filter(m=>m.studio===intent.option?.studio)
  const sources=[...new Set(matching.map(m=>m.source))]
  const qualities=matching.filter(m=>m.source===intent.option?.source)
  const duration=state?.duration??0
  const audioTracks=state?.tracks.filter(t=>t.type==='audio')??[]
  const subtitleTracks=state?.tracks.filter(t=>t.type==='sub')??[]
  const mute=useRef(65)
  return <section className={'cinema '+(full?'cinema-full':'')} tabIndex={-1}>
    <div className="cinema-head"><Button variant="ghost" onClick={()=>void close()}><ArrowLeft size={18}/> Назад</Button>
      <div><p className="eyebrow">КИНОЗАЛ</p><strong>{intent.title}</strong></div><span className="mpv-tag">MPV</span></div>
    <div className="screen" ref={surface}>
      {!ready&&<div className="screen-content">
        <Film size={40}/><h2>{failure?'Видео не открылось':ended?'Просмотр завершён':'Открываем видео…'}</h2>
        <p>{failure||(ended?(nextOption&&autoplay?'Следующая серия откроется автоматически.':'Позиция сохранена в истории просмотра.'):'Подключаем видеодвижок MPV')}</p>
        {(failure||ended)&&desktop&&<div className="hero-actions"><Button variant="primary" onClick={()=>onPlayRef.current({...intent,restart:!!ended})}><RotateCcw size={17}/>{ended?'С начала':'Повторить'}</Button>
        {nextOption&&ended&&<Button onClick={goNext}><SkipForward size={17}/> Следующая</Button>}</div>}
      </div>}
    </div>
    <div className="play-controls">
      {state?.buffering&&<p className="control-error" role="status">Буферизация видео…</p>}
      {state?.warning&&<p className="control-error" role="status">{state.warning}</p>}
      <div className="timeline"><span>{timeLabel(seek??state?.position??0)}</span><input type="range" aria-label="Позиция" disabled={!ready||!duration}
        min={0} max={duration||1} step={.25} value={Math.min(duration,seek??state?.position??0)} onChange={e=>setSeek(+e.target.value)}
        onPointerUp={e=>{void control('seek',+e.currentTarget.value);setSeek(undefined)}} onBlur={()=>setSeek(undefined)}
        onKeyUp={e=>{if(e.key.startsWith('Arrow')||e.key==='Home'||e.key==='End'){void control('seek',+e.currentTarget.value);setSeek(undefined)}}}/><span>{timeLabel(duration)}</span></div>
      <div className="transport">
        <Button variant="primary" size="icon" disabled={!ready} aria-label={state?.paused?'Воспроизвести':'Пауза'} onClick={()=>void control('pause')}>{state?.paused?<Play size={18} fill="currentColor"/>:<Pause size={18} fill="currentColor"/>}</Button>
        <Button variant="ghost" size="icon" disabled={!ready} aria-label="Назад 10 секунд" title="Назад на 10 секунд" onClick={()=>void control('skip',-10)}><RotateCcw size={18}/></Button>
        <Button variant="ghost" size="icon" disabled={!ready} aria-label="Вперёд 10 секунд" title="Вперёд на 10 секунд" onClick={()=>void control('skip',10)}><FastForward size={18}/></Button>
        <Button variant="ghost" size="icon" disabled={!ready} aria-label="Выключить или включить звук" onClick={()=>{if(state?.volume){mute.current=state.volume;void control('volume',0)}else void control('volume',mute.current)}}>{state?.volume?<Volume2 size={18}/>:<VolumeX size={18}/>}</Button>
        <input className="volume" type="range" aria-label="Громкость" min="0" max="100" step="2" disabled={!ready} value={volume??state?.volume??100} onChange={e=>setVolume(+e.target.value)} onPointerUp={e=>{void control('volume',+e.currentTarget.value);setVolume(undefined)}} onKeyUp={e=>{void control('volume',+e.currentTarget.value);setVolume(undefined)}} onBlur={()=>setVolume(undefined)}/>
        <div className="transport-spacer"/>
        {nextOption&&<Button size="small" onClick={goNext}><SkipForward size={16}/> Следующая</Button>}
        <select aria-label="Скорость" value={state?.speed??1} disabled={!ready} onChange={e=>void control('speed',+e.target.value)}>{[.5,.75,1,1.25,1.5,2].map(n=><option key={n} value={n}>{n}×</option>)}</select>
        <Button variant="ghost" size="icon" aria-label={full?'Выйти из полноэкранного режима':'На весь экран'} disabled={!desktop} onClick={()=>void toggleFull()}>{full?<Minimize size={19}/>:<Maximize size={19}/>}</Button>
      </div>
      <div className="player-options">
        <label><AudioLines size={16}/><select aria-label="Аудиодорожка" disabled={!ready||audioTracks.length===0} value={state?.tracks.find(t=>t.type==='audio'&&t.selected)?.id??''} onChange={e=>void control('audio',+e.target.value)}><option value="" disabled>{audioTracks.length?'Аудиодорожка':'Нет аудиодорожек'}</option>{audioTracks.map(t=><option key={t.id} value={t.id}>{t.title||'Аудио '+t.id}{t.lang?' · '+t.lang:''}</option>)}</select></label>
        <label><Captions size={16}/><select aria-label="Субтитры" disabled={!ready||subtitleTracks.length===0} value={state?.tracks.find(t=>t.type==='sub'&&t.selected)?.id??'no'} onChange={e=>void control('sub',e.target.value==='no'?'no':+e.target.value)}><option value="no">{subtitleTracks.length?'Без субтитров':'Нет субтитров'}</option>{subtitleTracks.map(t=><option key={t.id} value={t.id}>{t.title||'Субтитры '+t.id}{t.lang?' · '+t.lang:''}</option>)}</select></label>
        <Button size="small" disabled={!ready} onClick={()=>void addSubtitles()}>Открыть субтитры…</Button>
        {studios.length>0&&<select aria-label="Озвучка" value={intent.option?.studio||''} onChange={e=>{const m=options.find(m=>m.studio===e.target.value);if(m)swap(m)}}>{studios.map(s=><option key={s}>{s}</option>)}</select>}
        {sources.length>0&&<select aria-label="Источник" value={intent.option?.source||''} onChange={e=>{const m=matching.find(m=>m.source===e.target.value);if(m)swap(m)}}>{sources.map(s=><option key={s}>{s}</option>)}</select>}
        {qualities.length>1&&<select aria-label="Качество и версия" value={intent.option?.id||''} onChange={e=>{const m=qualities.find(m=>m.id===e.target.value);if(m)swap(m)}}>{qualities.map(m=><option key={m.id} value={m.id}>{[m.quality,m.version].filter(Boolean).join(' · ')||'Исходное'}</option>)}</select>}
      </div>{notice&&<p className="control-error" role="alert">{notice}</p>}
    </div>
  </section>
}
