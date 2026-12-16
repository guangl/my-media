const stops = {},
  completed = new Set(),
  workPrefs = loadWorkPrefs(),
  removed = new Set()
let sessionPrefs = {},
  skipped = '',
  undoSkip = null,
  skipTimer,
  volume = 70
function suggested(i) {
  const x = lastVideo(i)
  if (!completed.has(x.cut) || !x.n) return x
  const next = following(x)
  return next && !pending(next) ? next : x
}
function following(x) {
  if (!x.n) return null
  if (x.n < seasonCount(x.i, x.s)) return target(x.i, x.n + 1, x.s)
  return x.i !== 4 && x.s === 1 ? target(x.i, 1, 2) : null
}
function finishMessage(x) {
  if (!completed.has(x.cut)) return ''
  const next = following(x)
  return next ? (pending(next) ? '下一集' + pending(next) : '已看完') : '已看完'
}
function saveStop(x, t, done) {
  stops[x.cut] = Math.floor(t)
  progress[x.cut] = done ? 0 : stops[x.cut]
  if (done) completed.add(x.cut)
  else completed.delete(x.cut)
  if (x.n) epMarks[x.key] = done
  if (!x.n && seen.includes(x.i) !== done) flip(seen, x.i)
}
function quickMark(i, s, n, done) {
  const x = target(i, n, s)
  saveStop(x, 0, done)
  if (lastVideo(i).cut === x.cut) pos[i] = 0
  dismiss()
  content()
  tip(done ? '已标为已看' : '已标为未看')
}
function hideResume(i) {
  removed.add(i)
  dismiss()
  content()
  tip('已移出继续观看，保留历史')
  const b = document.createElement('button')
  b.textContent = '撤销'
  b.onclick = () => {
    removed.delete(i)
    content()
    $('.toast')?.remove()
  }
  $('.toast').append(b)
}
function workMenu(i, x = lastVideo(i)) {
  const watched =
    epMarks[x.key] ??
    (completed.has(x.cut) ||
      seen.includes(i) ||
      (x.s === initial(i) && x.n < stories[i]?.[0]))
  const args = [i, x.s, x.n || 'undefined'].join(',')
  modal(
    names[i],
    '<p>' +
      describeVideo(x) +
      '</p><div class="inline">' +
      B(
        '查看详情',
        x.n ? 'showEpisode(' + [i, x.n, x.s] + ')' : "go('作品详情'," + i + ')',
      ) +
      B(
        '从头播放',
        'dismiss();playVideo(target(' +
          i +
          ',' +
          (x.n || 'undefined') +
          ',' +
          x.s +
          '),true)',
      ) +
      B(
        watched ? '标为未看' : '标为已看',
        'quickMark(' + args + ',' + !watched + ')',
      ) +
      B(
        fav.includes(i) ? '取消收藏' : '加入收藏',
        'flip(fav,' + i + ');dismiss();content()',
      ) +
      B('加入播放列表', 'addList([' + i + '])') +
      B(
        '下载',
        'download([' +
          i +
          '],target(' +
          i +
          ',' +
          (x.n || 'undefined') +
          ',' +
          x.s +
          '))',
      ) +
      (pos[i] && !removed.has(i)
        ? B('移出继续观看', 'hideResume(' + i + ')')
        : '') +
      '</div>',
  )
}
bindHold(document, '[data-work],.epgrid [data-episode]', (el) => {
  if (el.dataset.work !== undefined) workMenu(+el.dataset.work)
  else workMenu(workId, target(workId, +el.dataset.episode, season))
})
function loadWorkPrefs() {
  try {
    const data = JSON.parse(localStorage.getItem(key + '.works'))
    if (data && typeof data === 'object' && !Array.isArray(data)) return data
  } catch {}
  return {}
}
function persistWorkPrefs(message) {
  try {
    localStorage.setItem(key + '.works', JSON.stringify(workPrefs))
    dialog.querySelector('output').textContent = message
  } catch {
    dialog.querySelector('output').textContent =
      '本地存储不可用，偏好仅在本页有效'
  }
}
function skipRules(i) {
  return { 片头: pref.片头, 片尾: pref.片尾, ...workPrefs[i] }
}
function changeWork(i, n, v) {
  const settings = (workPrefs[i] ??= {})
  if (v.startsWith('跟随全局')) delete settings[n]
  else settings[n] = v
  persistWorkPrefs('已更新作品偏好')
}
function resetWork(i) {
  delete workPrefs[i]
  workSettings(i)
  persistWorkPrefs('已恢复全局偏好')
}
function workSettings(i) {
  const fields = [
    ['播放速度', 'speed', '默认倍速'],
    ['音轨', 'track', '首选音轨'],
    ['字幕', 'sub', '首选字幕'],
  ]
  if (stories[i])
    fields.push(['片头', '片头', '片头'], ['片尾', '片尾', '片尾'])
  modal(
    names[i] + ' · 作品播放偏好',
    fields
      .map(([label, n, k]) =>
        line(
          label,
          sel(
            label,
            ['跟随全局 · ' + pref[k], ...controls[k]],
            workPrefs[i]?.[n],
            'changeWork(' + i + ",'" + n + "',this.value)",
          ),
        ),
      )
      .join('') +
      B('恢复全局偏好', 'resetWork(' + i + ')') +
      ' <output aria-live="polite"></output>',
  )
}
function defaultsForPlayback() {
  return {
    sub: pref.首选字幕,
    track: pref.首选音轨,
    speed: pref.默认倍速,
    delay: '0 ms',
    audioDelay: '0 ms',
  }
}
function setSpeed(d) {
  const el = $('.deck select')
  el.selectedIndex = Math.min(
    el.options.length - 1,
    Math.max(0, el.selectedIndex + d),
  )
  sessionPrefs.speed = el.value
  wake()
}
function playbackKey(e) {
  if (/INPUT|SELECT|TEXTAREA/.test(e.target.tagName)) return
  if (locked) {
    e.preventDefault()
    return
  }
  let d = e.code === 'ArrowRight' ? 1 : e.code === 'ArrowLeft' ? -1 : 0
  if (d && e.shiftKey && !e.metaKey && !e.ctrlKey) adjacent(d)
  else if (e.ctrlKey && e.metaKey && e.code === 'KeyF') full()
  else if (e.ctrlKey && e.metaKey && e.code === 'KeyP') mini()
  else if (e.metaKey || e.ctrlKey) return
  else if (e.code === (pref.播放暂停 === '空格' ? 'Space' : 'KeyK')) toggle()
  else if (e.code === (pref.下一集 === 'N' ? 'KeyN' : 'ArrowRight')) adjacent(1)
  else if (e.code === (pref.上一集 === 'P' ? 'KeyP' : 'ArrowLeft')) adjacent(-1)
  else if (d) seek(d * parseInt(d > 0 ? pref.快进时长 : pref.后退时长))
  else if (e.key === 'ArrowUp' || e.key === 'ArrowDown')
    $('#volume').value = volume = Math.max(
      0,
      Math.min(100, +$('#volume').value + (e.key === 'ArrowUp' ? 5 : -5)),
    )
  else if (e.shiftKey && ['BracketLeft', 'BracketRight'].includes(e.code))
    setSpeed(e.code === 'BracketLeft' ? -1 : 1)
  else return
  e.preventDefault()
  wake()
}
function skipNow(cue) {
  if (!cue || locked) return
  skipped = cue.name
  undoSkip = sec
  sec = cue.to
  if (cue.name === '片尾') {
    playing = false
    skipTimer = setTimeout(() => {
      if (undoSkip != null && !locked) {
        undoSkip = null
        playing = true
        sync()
      }
    }, 4500)
  } else
    skipTimer = setTimeout(() => {
      undoSkip = null
      if (current !== null) sync()
    }, 4500)
  sync()
}
function skipButton() {
  const button = $('.skip')
  const cue = skipCue(sec, mins[current] * 60, playingNum, skipRules(current))
  paintCue(button, cue, undoSkip !== null, skipped, locked)
  button.onclick = () => {
    if (locked) return
    if (undoSkip === null) return skipNow(cue)
    clearTimeout(skipTimer)
    sec = undoSkip
    undoSkip = null
    playing = true
    sync()
  }
}
function findEpisode(q) {
  const parsed = episodeQuery(q)
  if (!parsed) return []
  return all
    .filter((i) => stories[i] && hay(i).includes(parsed.title))
    .flatMap((i) => {
      const s = parsed.season || initial(i),
        n = parsed.number
      if (s < 1 || s > (i === 4 ? 1 : 3) || n < 1 || n > seasonCount(i, s))
        return []
      return [[i, n, episodeText(i, n, s).join('｜'), s]]
    })
}
let downloadTarget
function planDownloads() {
  const [scope, v] = Array.from(
    dialog.querySelectorAll('select'),
    (e) => e.value,
  )
  const result = new Map()
  for (const i of activeIds) {
    const x = downloadTarget?.i === i ? downloadTarget : lastVideo(i)
    const seasons =
      x.n && ['整部', '全部所选'].includes(scope) && i !== 4 ? [1, 2, 3] : [x.s]
    for (const s of seasons) {
      const numbers =
        x.n && scope !== '当前集'
          ? Array.from({ length: seasonCount(i, s) }, (_, k) => k + 1)
          : [x.n]
      for (const n of numbers) {
        const item = target(i, n, s, v)
        if (
          !pending(item) &&
          !copies.has(item.file) &&
          !down.some(([q]) => q.file === item.file)
        )
          result.set(item.file, item)
      }
    }
  }
  return [...result.values()]
}
function estimateDownloads() {
  const jobs = planDownloads()
  const gb = jobs.reduce((sum, x) => sum + copySize(x), 0)
  $('#estimate').textContent =
    jobs.length +
    ' 个新视频 · 预计 ' +
    gb.toFixed(1) +
    ' GB' +
    (gb > 86.4 ? ' · 超出本机可用空间（模拟）' : '')
}
function playHistory(k) {
  const x = historyIds[k],
    t = stops[x.cut]
  if (playVideo(x) && t && t < mins[x.i] * 60) {
    sec = t
    sync()
  }
}

function automaticSummary(pane) {
  if (pane === '设备与连接')
    return (
      block(
        line('家庭媒体库', offline ? '已离线' : '已连接') +
          line(
            '播放来源',
            offline ? '本机副本' : '本机优先，未下载时使用家庭媒体库',
          ),
      ) +
      '<p class="copy">下载会附带可用字幕、海报和作品资料。清理缓存会保留已下载的视频。</p>'
    )
  if (pane === '播放')
    return '<p class="copy">根据视频和显示器匹配解码方式、帧率和动态范围。网络缓冲自动调整。</p>'
  if (pane === '字幕与音频')
    return '<p class="copy">按语言偏好匹配字幕和音轨，跟随系统选择输出声道。播放时可临时切换。</p>'
  return ''
}
function downloadStatus(index) {
  if (!down[index][2]) return '已暂停'
  if (offline) return '等待连接'
  return down
    .filter((job) => job[2])
    .slice(0, 2)
    .includes(down[index])
    ? '18.6 MB/s'
    : '排队中'
}
function copySize(x) {
  return Number(weight(x.i)) * (x.v === '兼容版' ? 0.35 : 1)
}
