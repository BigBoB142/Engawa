import { describe, expect, it } from 'vitest'
import { editorial, episodeKey, episodes, findTitles, mergeCatalog, reel, reelEpisode, timeLabel } from './catalog'

describe('catalog',()=>{
  it('merges the same canonical title without destroying local artwork',()=>{
    const original=editorial[0]
    const entries=mergeCatalog([{...original,title:'Фрирен: Путешествие',poster:'',aliases:['Провожающая в последний путь']}])
    expect(entries.filter(t=>t.id===original.id)).toHaveLength(1)
    expect(findTitles(entries,'последний фрирен')[0].poster).toBe(original.poster)
  })
  it('searches across names and handles ё',()=>{
    expect(findTitles([{...reel,title:'Ёжик',originalTitle:'Hedgehog'}],'ежик hedgehog')).toHaveLength(1)
    expect(findTitles(editorial,'Cowboy')).toHaveLength(1)
    expect(findTitles(editorial,'no matching entry')).toHaveLength(0)
  })
  it('orders episodes while preserving stable resume keys and formats time',()=>{
    const last={...reelEpisode,id:'last',number:3,media:[]}
    expect(episodes({...reel,seasons:[{number:2,episodes:[last]},{number:1,episodes:[reelEpisode]}]})).toEqual([reelEpisode,last])
    expect(episodeKey(reel,reelEpisode)).toBe('engawa-reel/reel')
    expect(timeLabel(3662.8)).toBe('1:01:02')
  })
})
