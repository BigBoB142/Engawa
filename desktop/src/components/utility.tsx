import { Activity, Clock3, Database, ExternalLink, Headphones, Link, Play, RefreshCw, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { timeLabel } from '../domain/catalog'
import type { Anime, History, Settings, Snapshot } from '../domain/types'
import { Empty } from './catalog'
import { Button } from './ui/button'

export function Studios({items,onSelect}:{items:Anime[];onSelect:(name:string)=>void}) {
  const names=new Map<string,Set<string>>(['Studio Band','AnimeVost','AniDub'].map(n=>[n,new Set()]))
  for(const t of items)for(const s of t.seasons)for(const e of s.episodes)for(const m of e.media) {
    if(m.studio==='Engawa')continue
    if(!names.has(m.studio))names.set(m.studio,new Set())
    names.get(m.studio)?.add(t.id)
  }
  return <><p className="eyebrow">ГОЛОСА КИНОТЕКИ</p><h1 className="page-title">Студии озвучивания</h1><p className="lead">Команды озвучивания и поставщики видео учитываются отдельно. Тайтлы появляются здесь, когда сервер сообщает о доступной дорожке.</p>
    <div className="studio-grid">{[...names].map(([name,ids],i)=><button className="studio" key={name} onClick={()=>onSelect(name)}><span className="studio-icon"><Headphones size={23}/></span><small>КОМАНДА / 0{i+1}</small><strong>{name}</strong><span>{ids.size?'Тайтлов: '+ids.size:'Нет подключённых озвучек'}</span></button>)}</div></>
}

export function HistoryList({items,onResume,onForget}:{items:History[];onResume:(h:History)=>void;onForget:(h:History)=>void}) {
  return <><p className="eyebrow">ЛИЧНЫЙ АРХИВ</p><h1 className="page-title">История просмотра</h1>
    {items.length?items.map(h=><div className="row" key={h.key}><div className="row-icon"><Clock3 size={19}/></div><div className="row-label"><strong>{h.title}</strong>
      <small>{h.completed?'Просмотрено':timeLabel(h.position)+(h.duration?' из '+timeLabel(h.duration):'')} · {new Date(h.updatedAt*1000).toLocaleDateString('ru-RU')}</small></div>
      <Button variant="primary" size="small" onClick={()=>onResume(h)}><Play size={14} fill="currentColor"/>{h.completed?'С начала':'Продолжить'}</Button>
      <Button variant="ghost" size="icon" aria-label={'Удалить из истории: '+h.title} onClick={()=>onForget(h)}><Trash2 size={17}/></Button></div>)
      :<Empty title="Вы ещё ничего не смотрели" description="Откройте локальное видео или ролик из демозала. Позиция появится здесь автоматически."/>}</>
}

export function Preferences({settings,onSave,onUrl}:{settings:Settings;onSave:(s:Settings)=>void;onUrl:(url:string)=>void}) {
  const [value,setValue]=useState(settings)
  const [url,setUrl]=useState('')
  return <><p className="eyebrow">ВАШ КИНОЗАЛ</p><h1 className="page-title">Настройки</h1><div className="settings-grid">
    <form className="panel" onSubmit={e=>{e.preventDefault();onSave(value)}}><Database size={23}/><h2>Сервер каталога</h2><p>Без сервера доступны стартовая подборка, локальная библиотека и воспроизведение файлов. Для собственного сервера укажите адрес API.</p>
      <label className="field-label">Адрес сервера<input placeholder="https://catalog.example.org" value={value.server} onChange={e=>setValue({...value,server:e.target.value})}/></label>
      <label className="toggle"><span>Автоматически включать следующую серию</span><input type="checkbox" checked={value.autoplay} onChange={e=>setValue({...value,autoplay:e.target.checked})}/></label>
      <Button type="submit" variant="primary">Сохранить</Button>
    </form>
    <form className="panel" onSubmit={e=>{e.preventDefault();onUrl(url.trim())}}><Link size={23}/><h2>Открыть поток</h2><p>Нужна прямая HTTPS-ссылка на видео или поддерживаемый поток. Плеер не открывает страницы сайтов и потоки с DRM.</p>
      <label className="field-label">Ссылка на видео<input type="url" value={url} onChange={e=>setUrl(e.target.value)} placeholder="https://…" required/></label>
      <Button type="submit"><ExternalLink size={16}/> Открыть в MPV</Button>
    </form></div></>
}

export function Sources({snapshot,loading,onRefresh}:{snapshot:Snapshot;loading:boolean;onRefresh:()=>void}) {
  const labels:Record<string,string>={healthy:'Работает',disabled:'Отключён',error:'Ошибка',pending:'Ожидает обновления'}
  return <><p className="eyebrow">ПОДКЛЮЧЕНИЯ</p><div className="section-head"><h1 className="page-title">Источники</h1>
    <Button onClick={onRefresh} disabled={loading}><RefreshCw size={16} className={loading?'spin':''}/>{loading?'Проверяем…':'Обновить каталог'}</Button></div>
    <p className="lead">{snapshot.mode==='local'?'Открыта локальная подборка. Чтобы подключить каталог, добавьте сервер в настройках.':snapshot.mode==='cached'?'Связь с сервером потеряна. Показан последний сохранённый каталог.':'Каталог загружается с подключённого сервера.'}</p>
    {snapshot.warning&&<p className="control-error" role="status">{snapshot.warning}</p>}
    {snapshot.sources.map(s=><div className="row" key={s.id}><div className="row-icon"><Activity size={19}/></div><div className="row-label"><strong>{s.name}</strong><small>{s.type==='metadata'?'Метаданные':s.type==='video'?'Видеопотоки':s.type} {s.updatedAt?' · '+new Date(s.updatedAt).toLocaleString('ru-RU'):''}{s.error?' · '+s.error:''}</small></div><span className={'source-state '+s.status}>{labels[s.status]||s.status}</span></div>)}
    {!snapshot.sources.length&&<Empty title="Нет внешних источников" description="Состояние адаптеров будет видно после подключения сервера."/>}</>
}
