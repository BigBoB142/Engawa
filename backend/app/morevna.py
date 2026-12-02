"""Official Morevna Project uploads, via the public PeerTube video API."""
from hashlib import sha256
import re

import httpx

from .adapters import Batch, SourceAdapter
from .contracts import Entry, Episode, Media

HOST = "https://peertube.touhoppai.moe"
UPLOADS = (
    (3,"344c70ac-667c-4ae1-9f10-39216304dcbd","ru","Русская версия"),
    (3,"4adb3a75-6784-4e99-8a5d-66d13578ba9d","en","Английская версия"),
    (4,"62db14e1-da3e-4f4f-816f-c57673303d25","ru","Русская версия"),
)
TITLES = {3:"Вторжение",4:"Эпизод 4"}


class MorevnaAdapter(SourceAdapter):
    def get_catalog(self, marker=""):
        by_episode: dict[int, list[Media]] = {}
        poster = ""
        with httpx.Client(base_url=HOST,follow_redirects=False,timeout=10,
                          headers={"User-Agent":"Engawa-Catalog/0.1","Accept":"application/json"}) as client:
            for number, uid, lang, label in UPLOADS:
                response=client.get(f"/api/v1/videos/{uid}")
                response.raise_for_status()
                video=response.json()
                owner=video.get("channel",{}).get("ownerAccount",{})
                if (video.get("uuid")!=uid or owner.get("name")!="morevna"
                    or owner.get("host")!="peertube.touhoppai.moe"
                    or "Attribution-ShareAlike 4.0" not in (video.get("description") or "")):
                    raise ValueError("unexpected Morevna ownership or license metadata")
                thumb=video.get("thumbnailPath") or ""
                if not poster and thumb.startswith("/lazy-static/thumbnails/"):
                    poster=HOST+thumb
                variants = []
                for playlist in video.get("streamingPlaylists",[]):
                    for item in playlist.get("files",[]):
                        url=item.get("playlistUrl","")
                        quality=item.get("resolution",{}).get("id")
                        prefix=f"{HOST}/static/streaming-playlists/hls/{uid}/"
                        if quality in (360,720,1080) and url.startswith(prefix) and re.fullmatch(
                            rf"[0-9a-f-]{{36}}-{quality}\.m3u8",url.removeprefix(prefix)
                        ):
                            variants.append((quality,url))
                if not variants:
                    raise ValueError("no HLS playlists supplied for an official Morevna upload")
                by_episode.setdefault(number,[]).extend(
                    Media(id=f"{lang}-{quality}",studio_id="morevna",studio="Morevna Project",
                          language=lang,version=label,quality=f"{quality}p",url=url,kind="hls")
                    for quality,url in sorted(set(variants),key=lambda pair: (pair[0]!=720,pair[0]))
                )
        entry=Entry(external_id="series",ids={"morevna":"series"},title="Моревна",original_title="Morevna",
                    aliases=["Марья Моревна","Morevna Project"],year=2016,kind="Веб-сериал",genres=["Фантастика","Сказка"],
                    description=("Футуристическая анимация по мотивам русской сказки о Марье Моревне. "
                                 "Автор: Morevna Project (morevnaproject.org). Выпуски 3.0.2 и 4.0.1: "
                                 "CC BY-SA 4.0. Трансляция оригинальных файлов с официального канала PeerTube."),
                    poster=poster,
                    episodes=[Episode(season=1,number=no,title=TITLES[no],media=options)
                              for no,options in sorted(by_episode.items())])
        return Batch("",sha256(entry.model_dump_json().encode()).hexdigest(),[entry])
