import { ArrowLeft, Layers3, Play } from 'lucide-react'
import { useState } from 'react'
import { episodeKey } from '../domain/catalog'
import type { Anime, LibraryStatus, PlayIntent } from '../domain/types'
import { Empty, LibrarySelector } from './catalog'
import { Button } from './ui/button'

export function Details({anime,onBack,onPlay,status,onSave}: {anime:Anime;onBack:()=>void;onPlay:(p:PlayIntent)=>void;status?:LibraryStatus;onSave:(v:LibraryStatus|null)=>void}) {
  const [season,setSeason]=useState(anime.seasons[0]?.number)
  const series=anime.seasons.find(s=>s.number===season)?.episodes??[]
  const [picks,setPicks]=useState<Record<string,string>>({})
  return <>
    <Button variant="ghost" className="back" onClick={onBack}><ArrowLeft size={17}/> Назад</Button>
    <section className="detail-hero">
      <img className="detail-bg" src={anime.banner||anime.poster} alt=""/>
      <img className="detail-poster" src={anime.poster} alt=""/>
      <div className="detail-body"><p className="eyebrow">{anime.originalTitle||'КАТАЛОГ ENGAWA'}</p><h1 className="page-title">{anime.title}</h1>
      <div className="chips">{[anime.year||'',anime.type,anime.status,...anime.genres].filter(Boolean).map(x=><span key={x}>{x}</span>)}</div>
      <p className="detail-desc">{anime.description||'Описание пока не добавлено.'}</p>
      <LibrarySelector value={status} onChange={onSave}/></div>
    </section>
    <section className="section">
      <div className="section-head"><div><p className="eyebrow">СЕЗОНЫ И ОЗВУЧКИ</p><h2>Эпизоды</h2></div>
      {!!anime.seasons.length&&<select value={season} aria-label="Сезон" onChange={e=>setSeason(+e.target.value)}>{anime.seasons.map(s=><option key={s.number} value={s.number}>Сезон {s.number}</option>)}</select>}</div>
      {series.length?series.map(ep=>{
        const choice=ep.media.find(m=>m.id===picks[ep.id])||ep.media[0]
        return <div className="row episode-row" key={ep.id}><div className="row-icon"><Layers3 size={19}/></div><div className="row-label"><small>СЕРИЯ {String(ep.number).padStart(2,'0')}</small><strong>{ep.title||'Эпизод '+ep.number}</strong></div>
          {choice?<><select aria-label={'Озвучка и источник, серия '+ep.number} value={choice.id} onChange={e=>setPicks({...picks,[ep.id]:e.target.value})}>{ep.media.map(m=><option key={m.id} value={m.id}>{[m.studio,m.version,m.source,m.quality].filter(Boolean).join(' · ')}</option>)}</select>
          <Button variant="primary" onClick={()=>onPlay({key:episodeKey(anime,ep),title:anime.title+' · Серия '+ep.number,media:choice.url,anime,episode:ep,option:choice})}><Play size={16} fill="currentColor"/> Смотреть</Button></>:<small>Видео недоступно</small>}</div>
      }):<Empty title="Пока только карточка" description="У Engawa нет подключённого источника эпизодов для этого тайтла. Вы можете сохранить его в библиотеку."/>}
    </section>
  </>
}
