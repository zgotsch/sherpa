# Sherpa Stageshow demo

Product illustration for the Sherpa portrait companion, built with
[Benji Taylor’s Stageshow](https://github.com/benjitaylor/skills/tree/main/stageshow) kit.

```sh
cd stageshow
npm install
npm run dev
```

Open the playground, pick **Sherpa portrait**, or film directly:

```sh
node scripts/film.mjs "http://stageshow.localhost:<port>/?capture=sherpa-demo" --out rehearsal/still.png --still --gate
node scripts/film.mjs "http://stageshow.localhost:<port>/?capture=sherpa-demo" --out rehearsal/loop.png --gate
```

Large film PNGs under `rehearsal/` are gitignored; scene source and `REHEARSAL.md` are committed.
See `examples/sherpa-demo/REHEARSAL.md` for how to re-film.
