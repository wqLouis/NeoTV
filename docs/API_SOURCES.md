# API Sources

NeoTV aggregates video search results from third-party AppleCMS ("资源站") API
endpoints. This document records which endpoints are verified working and when
they were last checked.

A source only counts as usable here if **all three** steps succeed:

1. `GET {api}/api.php/provide/vod/?ac=videolist&wd=<title>` returns JSON with a
   non-empty `list`.
2. `GET {api}/api.php/provide/vod/?ac=videolist&ids=<vod_id>` returns
   `vod_play_url` containing an `.m3u8` URL.
3. That `.m3u8` URL actually serves an `#EXTM3U` playlist.

Step 3 is the one that fails most often: an API can answer searches cheerfully
while its CDN refuses the stream (403, TLS reset), which makes the source useless
for playback even though it looks healthy.

## Verified sources

Last verified: **2026-12-11**. Probe title: `斗罗大陆`.

| id       | name         | endpoint                     | search latency | probe result           |
| -------- | ------------ | ---------------------------- | -------------- | ---------------------- |
| `bfzy`   | 暴风资源     | `https://bfzyapi.com`        | 0.14 s         | playable, 182 episodes |
| `ffzy`   | 非凡影视     | `http://ffzy5.tv`            | 0.47 s         | playable, 363 episodes |
| `wujin`  | 无尽资源     | `https://api.wujinapi.me`    | 0.37 s         | playable, 182 episodes |
| `dyttzy` | 电影天堂资源 | `http://caiji.dyttzyapi.com` | 0.62 s         | playable, 195 episodes |
| `ruyi`   | 如意资源     | `https://cj.rycjapi.com`     | 0.47 s         | playable, 195 episodes |
| `mdzy`   | 魔都资源     | `https://www.mdzyapi.com`    | 0.55 s         | playable, 101 episodes |
| `ikun`   | iKUN资源     | `https://ikunzyapi.com`      | 0.45 s         | playable, 101 episodes |
| `zy360`  | 360资源      | `https://360zy.com`          | 0.37 s         | playable, 101 episodes |
| `zuid`   | 最大资源     | `https://api.zuidapi.com`    | 0.79 s         | playable               |

The list lives in two places that must stay in sync:

- `src-tauri/src/config.rs` — backend catalogue (used by speed tests)
- `src/lib/api/constants.ts` — frontend catalogue (used by search and playback)

## Removed sources

Removed on **2026-12-11** because they failed at least one of the three checks.

| id          | name       | endpoint                   | why it was removed                                                                  |
| ----------- | ---------- | -------------------------- | ----------------------------------------------------------------------------------- |
| `tyyszy`    | 天涯资源   | `https://tyyszy.com`       | answers `暂不支持搜索` (server-side search disabled) for every `wd=` query          |
| `yinghua`   | 樱花资源   | `https://m3u8.apiyhzy.com` | `403 Forbidden` on every path, with and without `Referer`, across repeated attempts |
| `xiaomaomi` | 小猫咪资源 | `https://zy.xiaomaomi.cc`  | `502` Cloudflare origin error                                                       |
| `heimuer`   | 黑木耳     | `https://json.heimuer.xyz` | serves a default `<title>welcome</title>` page, not an API                          |
| `wolong`    | 卧龙资源   | `https://wolongzyw.com`    | parked domain ("This domain is for sale")                                           |
| `mozhua`    | 魔爪资源   | `https://mozhuazy.com`     | parked domain ("This domain is for sale")                                           |
| `dbzy`      | 豆瓣资源   | `https://dbzy.com`         | `404` for the API path                                                              |
| `hwba`      | 华为吧资源 | `https://cjhwba.com`       | `405` for the API path                                                              |
| `wwzy`      | 旺旺短剧   | `https://wwzy.tv`          | returns the marketing website HTML, no API                                          |
| `jisu`      | 极速资源   | `https://jszyapi.com`      | API works, but the CDN (`vv.jisuzyv.com`) resets TLS/HTTP2 on every segment         |
| `baidu`     | 百度云资源 | `https://api.apibdzy.com`  | API works, but the CDN returns `403` for the stream with any `Referer`              |

Alternate hosts were probed for the dead domains (`cj.heimuer.xyz`,
`heimuer.tv`, `apiyhzy.com`, `cj.apiyhzy.com`, `dbzy.tv`, `api.dbzy.com`,
`json.cjhwba.com`, `api.wwzy.tv`, `api.mozhuazy.com`) — none resolved to a
working API, so there is no drop-in replacement.

## Re-checking the list

Run the three steps above for each endpoint; `curl` is enough:

```sh
UA='Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36'
API='https://bfzyapi.com'

# 1. search
curl -sS --compressed -A "$UA" -H 'Accept: application/json' \
  "$API/api.php/provide/vod/?ac=videolist&wd=%E6%96%97%E7%BD%97%E5%A4%A7%E9%99%86" | head -c 400

# 2. detail (vod_id from step 1)
curl -sS --compressed -A "$UA" -H 'Accept: application/json' \
  "$API/api.php/provide/vod/?ac=videolist&ids=12345" | head -c 800

# 3. playback
curl -sS -A "$UA" -H "Referer: https://<stream-host>/" -o /dev/null -w '%{http_code} %{size_download}\n' '<m3u8 url>'
```

Notes when probing:

- Use a browser user agent plus `Accept: application/json`; several hosts return
  HTML without them.
- Test from the region the app is used in — `403`s are frequently IP or WAF
  based.
- Some endpoints answer `ac=videolist` without `wd=` (latest releases) while
  rejecting keyword searches; that is not a usable source for NeoTV.

## Adding a source

1. Verify all three steps.
2. Add the entry to **both** `src-tauri/src/config.rs` and
   `src/lib/api/constants.ts` with the same id.
3. Update the tables above (and the verification date).
