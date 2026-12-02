import { motion } from 'framer-motion'
import { ArrowDownRight, ArrowRight, Bookmark, ChevronRight, Film, Play, SearchX } from 'lucide-react'
import { useState } from 'react'
import { findTitles, reel, statuses, timeLabel } from '../domain/catalog'
import type { Anime, History, LibraryStatus } from '../domain/types'
import { Button } from './ui/button'

export function Empty({ title, description }: {title: string; description: string}) {
  return <div className="empty"><span className="empty-icon"><SearchX size={22}/></span><h3>{title}</h3><p>{description}</p></div>
}
export function TitleGrid({ items, onSelect }: {items: Anime[]; onSelect:(anime:Anime)=>void}) {
  return <div className="title-grid">{items.map((anime,i)=><motion.button initial={{opacity:0,y:6}} animate={{opacity:1,y:0}}
    transition={{duration:.25, delay:Math.min(i,6)*.035}} className="title-card" key={anime.id} onClick={()=>onSelect(anime)}>
    <div className="poster">
      <img src={anime.poster} alt="" loading="lazy" onError={e=>{if(!e.currentTarget.src.endsWith('/art/cover-1.svg'))e.currentTarget.src='/art/cover-1.svg'}}/>
      <div className="poster-shade"/>
      <span className="poster-label">{anime.seasons.some(s=>s.episodes.some(e=>e.media.length))?<Play size={12} fill="currentColor"/>:<Film size={13}/>} {anime.type}</span>
      <span className="card-arrow"><ArrowDownRight size={17}/></span>
    </div><strong>{anime.title}</strong><small>{anime.year||'—'}{anime.genres[0]?' · '+anime.genres[0]:''}</small>
  </motion.button>)}</div>
}

export function Home({items,history,onSelect,onPlay,onResume,onCatalog}:{items:Anime[];history:History[];onSelect:(a:Anime)=>void;onPlay:()=>void;onResume:(h:History)=>void;onCatalog:()=>void}) {
  const recent=history.filter(h=>!h.completed&&h.position>=2).slice(0,3)
  const collection=items.filter(t=>t.id!==reel.id)
  const screening=history.find(h=>h.key==='engawa-reel/reel'&&!h.completed&&h.position>2)
  return <>
    <section className="hero">
      <div className="hero-frame"/><div className="hero-word" aria-hidden="true">縁側</div>
      <div className="hero-copy">
        <div className="hero-tag"><span className="pulse-dot"/> ENGAWA ORIGINALS</div>
        <p className="hero-kicker">ДОБРО ПОЖАЛОВАТЬ В КИНОЗАЛ</p>
        <h1>После<br/>заката<span>.</span></h1>
        <p className="hero-description">Там, где заканчивается день, начинается кино. Попробуйте плеер на авторском коротком метре Engawa.</p>
        <div className="hero-actions"><Button variant="primary" onClick={onPlay}><Play fill="currentColor" size={17}/>{screening?'Продолжить':'Смотреть демо'}</Button>
        <Button variant="secondary" onClick={()=>onSelect(reel)}>Подробнее <ChevronRight size={16}/></Button></div>
      </div>
      <div className="hero-caption"><span/> ДЕМОНСТРАЦИОННЫЙ РОЛИК <small>01 / 01</small></div>
    </section>
    {!!recent.length&&<section className="section"><div className="section-head"><div><p className="eyebrow">ВАША ИСТОРИЯ</p><h2>Продолжить просмотр</h2></div></div>
      <div className="recent-grid">{recent.map(h=><button className="recent-item" key={h.key} onClick={()=>onResume(h)}><Play size={17}/><div><strong>{h.title}</strong><small>С позиции {timeLabel(h.position)}</small></div><ChevronRight size={16}/></button>)}</div>
    </section>}
    <section className="section"><div className="section-head"><div><p className="eyebrow">ОТКРЫВАЙТЕ НОВОЕ</p><h2>Из каталога</h2></div><Button variant="ghost" onClick={onCatalog}>Весь каталог <ArrowRight size={17}/></Button></div>
      <TitleGrid items={collection.slice(0,6)} onSelect={onSelect}/>
    </section>
  </>
}
export function Catalog({items, query, onSelect, library, studio}:{items:Anime[];query:string;onSelect:(a:Anime)=>void;library?:Record<string,LibraryStatus>;studio?:string}) {
  const [genre,setGenre]=useState(''),[year,setYear]=useState(''),[type,setType]=useState(''),[status,setStatus]=useState(''),[sort,setSort]=useState('default'),[tab,setTab]=useState('')
  const options=items.filter(t=>!library||!!library[t.id]).filter(t=>!studio||t.seasons.some(s=>s.episodes.some(e=>e.media.some(m=>m.studio===studio))))
  const genres=[...new Set(options.flatMap(t=>t.genres))].sort((a,b)=>a.localeCompare(b,'ru')), years=[...new Set(options.map(t=>t.year).filter(Boolean))].sort((a,b)=>b-a)
  const types=[...new Set(options.map(t=>t.type).filter(Boolean))].sort(), states=[...new Set(options.map(t=>t.status).filter(Boolean))].sort()
  const output=findTitles(options,query).filter(t=>(!genre||t.genres.includes(genre))&&(!year||t.year===+year)&&(!type||t.type===type)&&(!status||t.status===status)&&(!tab||library?.[t.id]===tab))
  if(sort==='year')output.sort((a,b)=>b.year-a.year)
  if(sort==='name')output.sort((a,b)=>a.title.localeCompare(b.title,'ru'))
  return <section><p className="eyebrow">{library?'ЛИЧНАЯ КОЛЛЕКЦИЯ':studio?'КОМАНДА ОЗВУЧИВАНИЯ':'КИНОТЕКА'}</p><h1 className="page-title">{library?'Моя библиотека':studio||'Каталог'}</h1>
    {library?<div className="tabs">{[['','Всё'],...Object.entries(statuses)].map(([key,name])=><button key={key} className={key===tab?'active':''} onClick={()=>setTab(key)}>{name}</button>)}</div>:<div className="filters">
      <select aria-label="Жанр" value={genre} onChange={e=>setGenre(e.target.value)}><option value="">Все жанры</option>{genres.map(g=><option key={g}>{g}</option>)}</select>
      <select aria-label="Год" value={year} onChange={e=>setYear(e.target.value)}><option value="">Все годы</option>{years.map(y=><option key={y}>{y}</option>)}</select>
      <select aria-label="Тип" value={type} onChange={e=>setType(e.target.value)}><option value="">Все форматы</option>{types.map(g=><option key={g}>{g}</option>)}</select>
      <select aria-label="Статус выхода" value={status} onChange={e=>setStatus(e.target.value)}><option value="">Все статусы</option>{states.map(g=><option key={g}>{g}</option>)}</select>
      <select aria-label="Сортировка" value={sort} onChange={e=>setSort(e.target.value)}><option value="default">По умолчанию</option><option value="year">Сначала новые</option><option value="name">По названию</option></select>
    </div>}
    <p className="result-count">Найдено: {output.length}</p>
    {output.length?<TitleGrid items={output} onSelect={onSelect}/>:<Empty title={library?'Здесь пока пусто':'Ничего не найдено'} description={library?'Добавьте тайтл в библиотеку на его странице.':studio?'Для этой команды нет подключённых вариантов воспроизведения.':'Попробуйте изменить запрос или сбросить фильтры.'}/>}
  </section>
}
export function LibrarySelector({value,onChange}:{value?:LibraryStatus;onChange:(s:LibraryStatus|null)=>void}) {
  return <label className="library-select"><Bookmark size={17}/><select aria-label="Статус в библиотеке" value={value||''} onChange={e=>onChange((e.target.value||null) as LibraryStatus|null)}>
    <option value="">{value?'Убрать из библиотеки':'В библиотеку'}</option>{Object.entries(statuses).map(([key,title])=><option key={key} value={key}>{title}</option>)}
  </select></label>
}
