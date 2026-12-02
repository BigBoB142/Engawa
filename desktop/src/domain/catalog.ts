import type { Anime, Episode, LibraryStatus, Media } from './types'

const demoMedia: Media = { id: 'engawa:reel:local', studio: 'Engawa', source: 'Встроенный файл', quality: '540p', url: 'engawa:reel' }
export const reelEpisode: Episode = { id:'reel', number:1, title:'После заката', media:[demoMedia] }
export const reel: Anime = {id:'engawa-reel', title:'После заката', originalTitle:'ENGAWA ORIGINALS', description:'Короткий ролик, созданный для проверки кинозала Engawa. Откройте его, чтобы попробовать перемотку, две звуковые дорожки и субтитры — даже без сети.', year:2026, type:'Короткий метр',status:'Завершён', genres:['Атмосфера'],poster:'/art/cover-1.svg',banner:'/art/dusk.svg',seasons:[{number:1,episodes:[reelEpisode]}]}

export const editorial: Anime[] = [
  ['mal:52991','Фрирен','Sousou no Frieren',2023,'Фэнтези','Победив Владыку демонов, эльфийка-маг снова отправляется в путь, чтобы лучше понять людей, с которыми разделила прошлое.'],
  ['mal:40834','Рейтинг короля','Ousama Ranking',2021,'Приключения','Юный принц Боджи, которого недооценивает весь двор, находит друга и отправляется искать собственный путь к трону.'],
  ['mal:1535','Тетрадь смерти','Death Note',2006,'Триллер','Старшеклассник находит тетрадь, способную убивать, и вступает в интеллектуальную дуэль с загадочным детективом.'],
  ['mal:1','Ковбой Бибоп','Cowboy Bebop',1998,'Фантастика','Космические охотники за головами ищут очередную работу, пока каждого из них настигает прошлое.'],
  ['mal:19','Монстр','Monster',2004,'Триллер','Когда спасённый им пациент исчезает, хирург начинает расследование, которое ставит под сомнение последствия его решения.'],
  ['mal:457','Мастер муси','Mushishi',2005,'Мистика','Странник Гинко встречает людей, чьи жизни меняются под влиянием загадочных существ, называемых муси.'],
].map(([id,title,originalTitle,year,genre,description],i) => ({
  id:String(id),title:String(title),originalTitle:String(originalTitle),description:String(description),year:Number(year),
  type:'Сериал',status:'',genres:[String(genre)],poster:'/art/cover-'+(i+1)+'.svg',seasons:[]
}))
export const statuses: Record<LibraryStatus,string> = {watching:'Смотрю', completed:'Просмотрено', planned:'Отложено', favorite:'Избранное'}

export function mergeCatalog(remote: Anime[]) {
  const items = new Map([reel,...editorial].map(v=>[v.id,v]))
  for (const t of remote) {
    const old=items.get(t.id)
    items.set(t.id,{...t,poster:t.poster||old?.poster||'/art/cover-1.svg',banner:t.banner||old?.banner})
  }
  return [...items.values()]
}
export function findTitles(items: Anime[], query: string) {
  const tokens = query.trim().toLocaleLowerCase('ru').replaceAll('ё','е').split(/\s+/).filter(Boolean)
  return items.filter(t=>{
    const text=[t.title,t.originalTitle,...(t.aliases??[])].join(' ').toLocaleLowerCase('ru').replaceAll('ё','е')
    return tokens.every(token=>text.includes(token))
  })
}
export function episodeKey(anime: Anime, ep: Episode) {return anime.id+'/'+ep.id}
export function episodes(anime: Anime) {return [...anime.seasons].sort((a,b)=>a.number-b.number).flatMap(s=>[...s.episodes].sort((a,b)=>a.number-b.number))}
export function timeLabel(t: number) {
  const sec=Math.max(0,Math.floor(t)||0)
  const digits=(v:number)=>String(v).padStart(2,'0')
  return sec>=3600?[Math.floor(sec/3600),digits(Math.floor(sec%3600/60)),digits(sec%60)].join(':'):[Math.floor(sec/60),digits(sec%60)].join(':')
}
