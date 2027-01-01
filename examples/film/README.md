# Film

A video file as a tile. `film.ts` is a program of its own that talks to phux
2.0 through [creators](../../docs/creators.md); phux itself knows nothing about
video. It needs [Bun](https://bun.sh) and `ffmpeg`.

```sh
phux creator run -- bun examples/film/film.ts holiday.mp4
```

Space stops and starts it, and the left and right arrows go ten seconds back
and on. A script uses the methods `play`, `pause`, `seek` and `look`. There is
no sound. Nothing is decoded while nobody looks, and the film goes on where it
is when you look again, also after `phux upgrade`.
