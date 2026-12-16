const titles =
    '潮汐来信 东京暮色 星环之外 大漠回声 雪线之上 森林来客 夜行电台 深蓝之境 雾都档案'.split(
      ' ',
    ),
  types = '全部 电影 电视剧 番剧 纪录片'.split(' '),
  k = [2, 3, 1, 1, 4, 3, 2, 4, 1],
  years = [2026, 2025, 2026, 2024, 2025, 2026, 2024, 2023, 2025],
  all = titles.map((_, i) => i),
  pages = ['首页', '媒体库', '我的', '搜索']
const I = (n) => icons[n],
  B = (a, t, c = '', l = '') =>
    `<button data-a="${a}" class="${c}" ${l ? 'aria-label="' + l + '"' : ''}>${t}</button>`,
  R = (a, n, l, c = '') => B(a, I(n), 'round ' + c, l),
  G = '<div class=grow></div>',
  bg = (i) => `style="background-image:url(${images[i]})"`,
  tile = (i, t = '') =>
    `<span aria-hidden=true class=tile ${bg(i)}>${t}</span>`,
  line = (t, r) => `<div class=line><h2>${t}</h2>${G + r}</div>`,
  row = (a, n, t, s = '') =>
    B(
      a,
      I(n) + `<strong>${t}<small>${s}</small></strong>` + I('chevron-right'),
      'row',
    ),
  clock = (t) => new Date(t * 1000).toISOString().slice(t >= 3600 ? 11 : 14, 19)
function screen(el, index) {
  let tab = index ? 2 : 0,
    id = index == 2 ? 1 : 0,
    detail = false,
    player = false,
    offline = false,
    likes = new Set([1, 4, 6]),
    saved = new Set(['0-1/原盘', '0-2/原盘', '1-3/原盘', '2-1/原盘']),
    eps = [4, 3, 1, 1, 1, 1, 1, 1, 1],
    times = { '0-4': 1102, '1-3': 823, '2-1': 3290, '4-1': 540 },
    filter = 0,
    list = false,
    sort = false,
    q = '',
    stack = [],
    pos = 0,
    paused = false,
    marks = [],
    page = index === 2 ? '设置' : ''
  let latest = [...eps],
    playedVersions = {},
    versions = {},
    history = Object.keys(times),
    origin = null,
    railPositions = [],
    finished = new Set(['0-1', '0-2', '0-3', '1-1', '1-2'])
  const storageKey = 'mymedia.iphone.v2'
  const pref = {
    auto: true,
    appearance: '深色',
    speed: '1',
    sub: '简体中文',
    track: '原声',
    skip: 10,
    hidden: [],
    rewind: 0,
    works: {},
    rules: {},
    片头: '首集保留',
    片尾: '首集保留',
    pins: [],
    smart: null,
    order: [0, 1, 2, 3, 4, 5, 6],
    gestures: true,
    hideControls: true,
    defaultFilter: '全部状态',
    fontSize: '标准',
    accent: '薄荷',
  }
  let persisted = true
  try {
    Object.assign(pref, JSON.parse(localStorage.getItem(storageKey) || '{}'))
  } catch {
    persisted = false
  }
  window.addEventListener('preferences', ({ detail: update }) => {
    if (update === pref) return
    Object.assign(pref, update)
    applyTheme()
    if (
      !player &&
      !detail &&
      !get('dialog[open]') &&
      (!tab || page === '设置' || page === '首页栏目')
    ) {
      const rails = [...el.querySelectorAll('.rail')].map((r) => r.scrollLeft)
      render(get('.scroll').scrollTop)
      el.querySelectorAll('.rail').forEach(
        (r, j) => (r.scrollLeft = rails[j] || 0),
      )
    }
  })
  function savePrefs() {
    window.dispatchEvent(new CustomEvent('preferences', { detail: pref }))
    try {
      localStorage.setItem(storageKey, JSON.stringify(pref))
    } catch {
      persisted = false
    }
  }
  const theme = matchMedia('(prefers-color-scheme: light)')
  function applyTheme() {
    el.dataset.subtitle = pref.fontSize
    el.dataset.accent = pref.accent
    el.style.setProperty(
      '--tintChoice',
      pref.accent === '琥珀'
        ? '#ffca80'
        : pref.accent === '天蓝'
          ? '#9ddaff'
          : '#90efda',
    )
    el.classList.toggle(
      'light',
      pref.appearance === '浅色' ||
        (pref.appearance === '跟随系统' && theme.matches),
    )
  }
  theme.addEventListener('change', applyTheme)
  const positions = [0, 0, 0, 0]
  const edition = (s = key()) => versions[s] || '自动',
    file = (s = key(), choice = edition(s)) =>
      s + '/' + playbackVersion(choice, (v) => saved.has(s + '/' + v)),
    local = (s = key()) => saved.has(file(s)),
    available = (s) => !offline || local(s)
  const summary = [
    [
      '一封旧信把林遥带回故乡。',
      '没有署名的信指向旧码头。',
      '退潮后，海滩上露出一串数字。',
      '林遥在灯塔以南发现父亲的船。',
      '鲸群回到海湾，带来意外的线索。',
      '林遥终于写下回信。',
    ],
    [
      '末班车驶入陌生的终点站。',
      '站台上的晚霞定格在同一分钟。',
      '车窗映出另一座东京，站名却一模一样。',
      '两列车在隧道里短暂交错。',
      '雨夜里，一个熟悉的声音从广播传来。',
      '首班车即将发车，她必须做出选择。',
    ],
  ]
  let opts = {
    speed: ['播放速度', '1', '0.5', '0.75', '1', '1.25', '1.5', '2'],
    track: ['音轨', '原声', '原声', '普通话'],
    sub: ['字幕', '简体中文', '简体中文', '繁體中文', '关闭'],
    version: ['版本', '自动', '自动', '原盘', '兼容版'],
  }
  const key = (i = id, j = eps[i]) => i + '-' + j,
    dur = (i) => (k[i] == 1 ? 6360 : k[i] == 3 ? 1440 : 2700),
    episode = (i, j = eps[i]) =>
      k[i] == 1
        ? '电影'
        : j > 6
          ? 'S2 · 第 ' + (j - 6) + ' 集'
          : '第 ' + j + ' 集',
    progress = (i, t) => `<i><b style="width:${(100 * t) / dur(i)}%"></b></i>`,
    card = (i, w = false) =>
      B(
        w ? 'localPlay:' + key(i, latest[i]) : 'open:' + i,
        tile(
          i,
          w
            ? `<em>剩 ${Math.ceil((dur(i) - times[key(i, latest[i])]) / 60)} 分钟</em>${progress(i, times[key(i, latest[i])])}`
            : titles[i],
        ) +
          titles[i] +
          `<small>${w ? episode(i, latest[i]) + ' · ' + clock(times[key(i, latest[i])]) : years[i] + ' · ' + types[k[i]]}</small>`,
        'card ' + (w ? 'wide' : ''),
      ),
    rail = (t, ids, w = false) =>
      `<h2>${t}</h2><div class=rail>${ids.map((i) => card(i, w)).join('')}</div>`,
    grid = (ids) =>
      ids.length
        ? `<div class=grid>${ids.map((i) => card(i)).join('')}</div>`
        : '<p>暂无匹配作品</p>'
  function item(i, j, a, copy = '') {
    const t = times[key(i, j)]
    return B(
      a,
      tile(i, t ? progress(i, t) : '') +
        '<strong>' +
        titles[i] +
        '<small>' +
        episode(i, j) +
        ' · ' +
        (finished.has(key(i, j))
          ? '已看'
          : t
            ? '进度 ' + clock(t)
            : dur(i) / 60 + ' 分钟') +
        (copy
          ? ' · ' + copy + ' · 本机可播'
          : local(key(i, j))
            ? ' · 已下载'
            : offline
              ? ' · 未下载'
              : '') +
        '</small></strong>' +
        I(a.startsWith('localPlay') ? 'circle-play' : 'chevron-right'),
      'row',
    )
  }
  // The sample's six first-season entries retain their original playback keys.
  const seasonBase = (j) => (j > 6 ? 6 : 0)
  const seasonSize = (j) => (j > 6 ? 1024 : 6)
  const canAdvance = (i, j) => k[i] !== 1 && j < (i === 0 ? 1030 : 6)
  const missingEpisode = (i, j) => i === 0 && j === 6 + 513
  const titlesByEpisode = [
    ['归航', '无名信', '潮间带', '灯塔以南', '鲸落', '回信'],
    ['终点站', '晚霞', '另一座城', '交错', '雨夜', '首班车'],
  ]
  function phoneEpisodes() {
    const base = seasonBase(eps[id]),
      selected = eps[id] - base,
      count = seasonSize(eps[id])
    function locate() {
      if (player) return get('dialog button').click()
      eps[id] = latest[id]
      render(get('.scroll').scrollTop)
    }
    function describe(n) {
      const j = base + n,
        s = key(id, j),
        watched = finished.has(s),
        downloaded = local(s)
      const blocked = missingEpisode(id, j)
        ? '缺集'
        : offline && !downloaded
          ? '未下载'
          : ''
      return {
        title: titlesByEpisode[id]?.[j - 1],
        duration: dur(id) / 60,
        image: images[id],
        watched,
        downloaded,
        blocked,
        progress: (100 * (times[s] || 0)) / dur(id),
        status:
          blocked ||
          [watched ? '已看' : '', downloaded ? '已下载' : '']
            .filter(Boolean)
            .join(' · '),
      }
    }
    function choose(n) {
      const j = base + n
      if (player) {
        if (j === eps[id]) return get('dialog button').click()
        return start(id, j)
      }
      eps[id] = j
      render(get('.scroll').scrollTop)
    }
    return {
      selected,
      locate,
      count,
      describe,
      choose,
      compact: true,
      playing: player,
      quick: openPicker,
    }
  }
  function openPicker() {
    const options = phoneEpisodes()
    modal(
      '快速选集 · 第 ' + (seasonBase(eps[id]) ? 2 : 1) + ' 季',
      '<div class=episodePicker></div>',
    )
    episodePicker(get('dialog'), options)
  }
  function seasonRow() {
    const base = seasonBase(eps[id])
    const seasonMenu =
      id === 0
        ? '<select aria-label="季"><option>第 1 季</option><option ' +
          (base ? 'selected' : '') +
          '>第 2 季</option></select>'
        : '<b>第 1 季</b>'
    return (
      '<div class=episodeBar>' +
      seasonMenu +
      '<small>共 ' +
      seasonSize(eps[id]) +
      ' 集</small>' +
      G +
      B('quick', '快速选集 ' + I('chevron-right'), 'quick') +
      '</div><div class=epgrid aria-label="分集"></div>'
    )
  }
  function hero(i, d) {
    let j = d ? eps[i] : suggest(i),
      t = times[key(i, j)],
      can = available(key(i, j)),
      missing = missingEpisode(i, j)
    return `<div class=hero ${bg(i)}><div class=bar>${d ? R('back', 'chevron-left', '返回') : 'MyMedia'}${G}${d ? R('like', 'heart', likes.has(id) ? '取消收藏' : '收藏', likes.has(id) ? 'fill' : '') + R('more', 'ellipsis', '更多操作') : R('local', 'circle-arrow-down', '下载') + R('page:观看历史', 'history', '观看历史')}</div>${G}<h1>${titles[i]}</h1><div class=meta>${years[i]}　·　${types[k[i]]}　·　${k[i] == 1 ? '1 小时 46 分钟' : (i === 0 ? '第 ' + (j > 6 ? 2 : 1) + ' 季 · ' : '') + '全 ' + seasonSize(j) + ' 集'}　·　4K HDR</div><div class=actions>${missing ? '<button class="primary" disabled>缺集 · 暂不可播</button>' : B(can ? 'play:' + i : 'unavailable:' + key(i, j), I(can ? 'play' : 'wifi-off') + (can ? (finished.has(key(i, j)) ? '重新播放' : t ? '继续播放' : '播放') + (k[i] == 1 ? '' : ' 第 ' + (j - seasonBase(j)) + ' 集') + (t ? ' · ' + clock(t) : '') : '未下载 · 查看下载'), 'primary fill')}${d ? (can && t && !missing ? B('restart', '从头播放', 'restart') : '') : R('open:' + i, 'info', '查看详情')}</div></div>`
  }
  const group = (...rows) => '<div class=group>' + rows.join('') + '</div>'
  const entry = (title, icon, caption = '', action = 'page:' + title) =>
    B(
      action,
      '<span class=badge>' +
        I(icon) +
        '</span><strong>' +
        title +
        '</strong><small>' +
        caption +
        '</small>' +
        I('chevron-right'),
      'entry',
    )
  const heading = (title) =>
    '<div class=bar>' +
    R('back', 'chevron-left', '返回') +
    '<h2>' +
    title +
    '</h2><span class=balance></span></div>'
  const toggle = (action, title, on) =>
    '<button class=toggle role=switch aria-checked="' +
    on +
    '" data-a="' +
    action +
    '">' +
    title +
    '<span></span></button>'
  const select = (label, key, values) =>
    '<label class=choice>' +
    label +
    '<select aria-label="' +
    label +
    '" data-key="' +
    key +
    '">' +
    values
      .map(
        (v) =>
          '<option value="' +
          v +
          '" ' +
          (pref[key] == v ? 'selected' : '') +
          '>' +
          v +
          (key === 'speed'
            ? '×'
            : ['skip', 'rewind'].includes(key)
              ? ' 秒'
              : '') +
          '</option>',
      )
      .join('') +
    '</select></label>'
  const sections = [
    '继续观看',
    '最近添加',
    '接下来观看',
    '今日播出',
    '最近更新',
    '追番更新',
    '我的收藏',
  ]
  const hiddenResume = new Set(),
    stops = {},
    queue = new Map(),
    lists = [
      { name: '周末放映', ids: [2, 3] },
      { name: '正在追番', ids: [1, 5] },
    ]
  // The phone demo uses fictional credits and locally rendered initials.
  const credits = [
    [
      ['陈舟', '饰 林遥'],
      ['许棠', '饰 顾岚'],
      ['周屿', '饰 林川'],
      ['何青', '饰 沈宁'],
      ['苏雪', '导演'],
      ['赵远', '编剧'],
    ],
    [
      ['星野晴', '配音 遥香'],
      ['川岛遥', '配音 葵'],
      ['藤原澪', '配音 真奈'],
      ['浅野彻', '导演'],
    ],
    [
      ['何青', '饰 沈航'],
      ['赵远', '饰 江辰'],
      ['许棠', '饰 苏亦'],
      ['梁青', '导演'],
    ],
    [
      ['陈舟', '饰 阿远'],
      ['周屿', '饰 老吴'],
      ['苏雪', '饰 小满'],
      ['宋宁', '导演'],
    ],
    [
      ['苏雪', '巡护员 林夏'],
      ['许棠', '旁白'],
      ['何青', '摄影'],
      ['梁青', '导演'],
    ],
    [
      ['星野晴', '配音 小凛'],
      ['藤原澪', '配音 悠'],
      ['浅野彻', '导演'],
      ['川岛遥', '编剧'],
    ],
    [
      ['赵远', '饰 周一'],
      ['苏雪', '饰 江雨'],
      ['陈舟', '饰 阿南'],
      ['宋宁', '导演'],
    ],
    [
      ['苏雪', '海洋向导'],
      ['何青', '摄影'],
      ['周屿', '旁白'],
      ['梁青', '导演'],
    ],
    [
      ['何青', '饰 记者'],
      ['陈舟', '饰 侦探'],
      ['许棠', '饰 叶青'],
      ['赵远', '导演'],
    ],
  ]
  function castRail() {
    return (
      '<div class="castRail" role="group" aria-label="演职员">' +
      credits[id]
        .map(([name, part], index) =>
          B(
            'person:' + index,
            '<span class="portraitFallback" aria-hidden="true">' +
              name[0] +
              '</span><b>' +
              name +
              '</b><small>' +
              part +
              '</small>',
            'castMember',
          ),
        )
        .join('') +
      '</div>'
    )
  }
  const filters = ['全部状态', '未看', '已下载', '中文字幕', '收藏']
  let facet = Math.max(0, filters.indexOf(pref.defaultFilter)),
    recent = [],
    targetId = 0,
    targetEp = 1,
    locked = false,
    holdSpeed = false,
    hideTimer,
    toastTimer,
    skipUndo,
    skipped = '',
    stopTimer,
    sleepEnd = false,
    volume = 70,
    brightness = 90,
    listQueue = [],
    downloadPage = 0
  function suggest(m) {
    const j = latest[m]
    return finished.has(key(m, j)) &&
      canAdvance(m, j) &&
      !missingEpisode(m, j + 1)
      ? j + 1
      : j
  }
  function record() {
    const s = key(),
      t = times[s]
    stops[s] = t
    if (finishedAt(t, dur(id))) {
      finished.add(s)
      times[s] = 0
    }
  }
  function feedback(message, action = '', label = '撤销') {
    clearTimeout(toastTimer)
    get('.notice')?.remove()
    const n = document.createElement('div')
    n.className = 'notice'
    n.setAttribute('role', 'status')
    n.textContent = message
    if (action) n.insertAdjacentHTML('beforeend', B(action, label))
    el.append(n)
    toastTimer = setTimeout(() => n.remove(), 4200)
  }
  function workActions(m, j, full = false) {
    targetId = m
    targetEp = j
    const s = key(m, j)
    modal(
      titles[m],
      '<small>' +
        episode(m, j) +
        '</small>' +
        (!full
          ? row('focus:' + m + ':' + j, 'info', '查看详情') +
            row('again', 'rotate-ccw', '从头播放') +
            row('favorite', 'heart', likes.has(m) ? '取消收藏' : '加入收藏')
          : '') +
        row(
          'watchMenu',
          'check',
          '观看状态',
          finished.has(s) ? '已看' : '标记本集、此前分集或整季',
        ) +
        row('addList', 'list-video', '加入播放列表') +
        row('getCopy', 'download', '下载选项', '版本与批量下载') +
        row(
          'workPrefs',
          'monitor',
          '作品播放偏好',
          k[m] === 1 ? '倍速、音轨与字幕' : '倍速、音轨、字幕与片头片尾',
        ) +
        (times[key(m, latest[m])] && !hiddenResume.has(m)
          ? row('hideResume', 'x', '移出继续观看', '保留历史记录')
          : ''),
    )
  }
  bindHold(el, '.card[data-a],.epgrid [data-episode]', (b) => {
    if (b.dataset.episode)
      return workActions(id, seasonBase(eps[id]) + +b.dataset.episode)
    const m = parseInt(b.dataset.a.split(':')[1])
    workActions(m, latest[m])
  })
  function watchMenu() {
    const s = key(targetId, targetEp)
    modal(
      '观看状态',
      row(
        'markSeen:one',
        'check',
        finished.has(s) ? '标记未看' : '标记已看',
        episode(targetId, targetEp),
      ) +
        (k[targetId] === 1
          ? ''
          : row(
              'markSeen:before',
              'list',
              '此前分集标为已看',
              '仅限当前季，不含本集',
            ) +
            row('markSeen:season', 'check', '整季标为已看') +
            row('markSeen:all', 'check', '整部标为已看') +
            row('markSeen:reset', 'rotate-ccw', '整部标为未看')),
    )
  }
  function changeSeen(scope) {
    const m = targetId,
      j = targetEp,
      base = seasonBase(j),
      whole = ['all', 'reset'].includes(scope)
    const first = scope === 'one' ? j : whole ? 1 : base + 1
    const last =
      scope === 'one'
        ? j
        : scope === 'before'
          ? j - 1
          : whole
            ? m === 0
              ? 1030
              : 6
            : base + seasonSize(j)
    const seen =
      scope !== 'reset' && (scope !== 'one' || !finished.has(key(m, j)))
    for (let n = first; n <= last; n++) {
      if (missingEpisode(m, n)) continue
      const s = key(m, n)
      if (seen) finished.add(s)
      else finished.delete(s)
      if (times[s]) stops[s] = times[s]
      times[s] = 0
    }
    if (seen && last >= first && scope !== 'before') latest[m] = last
    if (whole && !seen) latest[m] = 1
    if (detail && id === m) eps[id] = suggest(m)
  }
  function listPage() {
    return lists
      .map(
        (l, n) =>
          '<div class=line><h2>' +
          l.name +
          '</h2>' +
          G +
          B(
            'pin:' + n,
            pref.pins.includes(n) ? '取消固定' : '固定到首页',
            'accent',
          ) +
          '</div>' +
          B(
            'runList:' + n,
            I('play') + '连续播放 · ' + l.ids.length + ' 部',
            'network',
          ) +
          l.ids
            .map(
              (m) =>
                '<div class=copy>' +
                item(m, suggest(m), 'open:' + m) +
                R('drop:' + n + ':' + m, 'x', '移出片单') +
                '</div>',
            )
            .join(''),
      )
      .join('')
  }
  function matchFilter(m, state = facet) {
    return [
      true,
      !finished.has(key(m, latest[m])) && !times[key(m, latest[m])],
      [...saved].some((f) => f.startsWith(m + '-')),
      m !== 3 && m !== 7,
      likes.has(m),
    ][state]
  }
  function searchGroups(aliases) {
    const t = q.trim().toLowerCase(),
      parsed = episodeQuery(t)
    if (!t)
      return (
        (recent.length
          ? line('最近搜索', B('clearRecent', '清除')) +
            recent
              .map((v, i) => row('recent:' + i, 'history', escapeText(v)))
              .join('')
          : '') +
        '<h2>浏览作品</h2>' +
        grid(all)
      )
    const matches = (m, text) => (titles[m] + aliases[m]).includes(text)
    const works = all.filter((m) => matches(m, t))
    const category = (name, html) =>
      html ? '<h2>' + name + '</h2>' + html : ''
    const episodes = []
    for (const m of all) {
      if (k[m] === 1) continue
      if (parsed && matches(m, parsed.title)) {
        const { number: n, season: s } = parsed
        const base = m === 0 && (s === 2 || (!s && n > 6)) ? 6 : 0
        if (n && s <= (m === 0 ? 2 : 1) && n <= seasonSize(base + 1))
          episodes.push([m, base + n])
      } else
        titlesByEpisode[m]?.forEach((name, n) => {
          if (name.includes(t)) episodes.push([m, n + 1])
        })
    }
    const castMatches = credits.flatMap((members, m) =>
      members.map(([name, part]) => ({ m, name, part })),
    )
    const people = castMatches.filter(({ name }) => name.includes(t))
    const characters = castMatches.filter(
      ({ part }) =>
        part.includes(t) && !['导演', '编剧', '摄影', '旁白'].includes(part),
    )
    const sets = lists.filter((l) => l.name.includes(t))
    return (
      category('作品', works.length ? grid(works) : '') +
        category(
          '分集',
          episodes
            .map(([m, j]) =>
              row(
                'focus:' + m + ':' + j,
                'film',
                titles[m] + ' · ' + episode(m, j),
                titlesByEpisode[m]?.[j - 1] || '查看分集',
              ),
            )
            .join(''),
        ) +
        category(
          '人物',
          people
            .map(({ m, name, part }) =>
              row('open:' + m, 'users', name, titles[m] + ' · ' + part),
            )
            .join(''),
        ) +
        category(
          '角色',
          characters
            .map(({ m, name, part }) =>
              row(
                'open:' + m,
                'circle-user-round',
                part.replace(/^(饰|配音) /, ''),
                name + ' · ' + titles[m],
              ),
            )
            .join(''),
        ) +
        category(
          '片单与合集',
          sets.map((l) => row('page:播放列表', 'list-video', l.name)).join(''),
        ) || '<p>没有匹配结果，试试片名、集号或拼音。</p>'
    )
  }
  function escapeText(t) {
    const node = document.createElement('span')
    node.textContent = t
    return node.innerHTML
  }
  function downloadDialog(m, j) {
    targetId = m
    targetEp = j
    if (offline) return modal('当前离线', row('local', 'download', '查看下载'))
    if (missingEpisode(m, j)) return modal('缺集', '<p>本集尚未入库。</p>')
    const scope = k[m] === 1 ? ['正片'] : ['当前集', '整季', '整部']
    modal(
      '下载到 iPhone',
      '<p>' +
        titles[m] +
        ' · ' +
        episode(m, j) +
        '</p>' +
        group(
          '<label class=choice>范围<select aria-label="下载范围">' +
            scope.map((v) => '<option>' + v + '</option>').join('') +
            '</select></label>',
          '<label class=choice>版本<select aria-label="下载版本"><option>原盘</option><option>兼容版</option></select></label>',
        ) +
        '<small>自动附带可用字幕、海报和作品资料</small>' +
        '<p class=estimate></p>' +
        B('save', '开始下载', 'network'),
    )
    get('dialog [aria-label="下载版本"]').value = file(key(m, j)).split('/')[1]
    estimate()
  }
  function downloadPlan() {
    const m = targetId,
      j = targetEp,
      range = get('dialog select').value,
      v = get('dialog [aria-label="下载版本"]').value
    const start =
      range === '整季' ? seasonBase(j) + 1 : range === '整部' ? 1 : j
    const end =
      range === '整季'
        ? seasonBase(j) + seasonSize(j)
        : range === '整部'
          ? m === 0
            ? 1030
            : 6
          : j
    const jobs = []
    for (let n = start; n <= end; n++) {
      const f = key(m, n) + '/' + v
      if (!missingEpisode(m, n) && !queue.has(f) && !saved.has(f)) jobs.push(f)
    }
    return jobs
  }
  const sizeOf = (f) => (f.endsWith('原盘') ? 2.3 : 0.65)
  function estimate() {
    const jobs = downloadPlan(),
      space =
        86.4 - [...saved, ...queue.keys()].reduce((v, f) => v + sizeOf(f), 0)
    const size = jobs.reduce((v, f) => v + sizeOf(f), 0)
    get('.estimate').textContent =
      jobs.length +
      ' 个新视频 · ' +
      size.toFixed(1) +
      ' GB / 可用 ' +
      space.toFixed(1) +
      ' GB' +
      (size > space ? ' · 空间不足' : '')
    get('dialog [data-a=save]').disabled = !jobs.length || size > space
  }
  function jobsView() {
    const running = [...queue.values()].filter((j) => !j.paused).slice(0, 2)
    return queue.size
      ? '<h2>下载队列</h2>' +
          [...queue]
            .map(([f, job]) => {
              const [s, v] = f.split('/'),
                [m, n] = s.split('-').map(Number)
              return (
                '<div class=copy><strong class=grow>' +
                titles[m] +
                ' · ' +
                episode(m, n) +
                '<small>' +
                v +
                ' · ' +
                (job.paused
                  ? '已暂停'
                  : offline
                    ? '等待连接'
                    : running.includes(job)
                      ? job.percent + '%'
                      : '排队中') +
                '</small></strong>' +
                B('holdJob:' + f, job.paused ? '继续' : '暂停', 'accent') +
                R('cancelJob:' + f, 'x', '取消下载') +
                '</div>'
              )
            })
            .join('')
      : ''
  }
  setInterval(() => {
    if (offline || !queue.size) return
    let changed = false
    for (const [f, j] of [...queue].filter(([, j]) => !j.paused).slice(0, 2)) {
      j.percent += 20
      if (j.percent >= 100) {
        saved.add(f)
        queue.delete(f)
        changed = true
      }
    }
    if (player || get('dialog[open]') || get('.results')) return
    if (
      (!detail && page === '下载') ||
      (changed && (!tab || tab === 2 || detail))
    )
      render(get('.scroll').scrollTop)
  }, 1000)
  function workSettings(m) {
    const names = ['speed', 'track', 'sub']
    if (k[m] !== 1) names.push('片头', '片尾')
    modal(
      '作品播放偏好',
      '<p>' +
        titles[m] +
        ' · 更改仅适用于此作品</p>' +
        group(
          ...names.map((n) => {
            const values = opts[n]?.slice(2) ?? skipModes
            const selected = (opts[n] ? pref.works : pref.rules)[m]?.[n]
            const label = opts[n]?.[0] ?? n
            const suffix = n === 'speed' ? '×' : ''
            return (
              '<label class="choice">' +
              label +
              '<select aria-label="' +
              label +
              '" data-work="' +
              n +
              '"><option value="">跟随全局 · ' +
              pref[n] +
              suffix +
              '</option>' +
              values
                .map(
                  (v) =>
                    '<option value="' +
                    v +
                    '" ' +
                    (v === selected ? 'selected' : '') +
                    '>' +
                    v +
                    suffix +
                    '</option>',
                )
                .join('') +
              '</select></label>'
            )
          }),
        ) +
        row('clearWork', 'rotate-ccw', '恢复全局默认'),
    )
  }
  let fillScreen = false,
    lastVolume = 70
  function playbackTools() {
    modal(
      '播放控制',
      '<div class="playOptions">' +
        B('speed', opts.speed[1] + '×', '', '播放速度') +
        B('sub', I('captions') + '字幕', '', '字幕') +
        B('track', I('audio-lines') + '音轨', '', '音轨') +
        '</div>' +
        row('bookmarkList', 'bookmark', '我的书签') +
        row('sleep', 'timer', '定时关闭', sleepEnd ? '本集结束' : '') +
        row('diagnostics', 'info', '播放信息'),
    )
  }
  function playerView() {
    const j = eps[id],
      series = k[id] !== 1,
      time = times[key()]
    const title = titlesByEpisode[id]?.[j - 1]
    const chapter = series
      ? '第 ' +
        (j > 6 ? 2 : 1) +
        ' 季 · 第 ' +
        (j - seasonBase(j)) +
        ' 集' +
        (title ? ' - ' + title : '')
      : '电影'
    return `<div class="player ${locked ? 'locked' : ''} ${fillScreen ? 'zoom' : ''}" ${bg(id)}>
      <div class="hudTop">
        ${B('close', I('x'), 'glass', '退出播放')}
        <div class="glass">${B('displayMode', '<svg viewBox="0 0 24 24" stroke="currentColor" stroke-width="2" fill="none"><rect x="2" y="5" width="20" height="14" rx="2"/><path d="M3 7h18M3 17h18"/></svg>', '', '切换画面比例') + B('lock', I(locked ? 'lock-keyhole' : 'lock-keyhole-open'), '', locked ? '解锁' : '锁定控件')}</div>
        <div class="glass sound"><output>${Math.round(volume)}%</output><input type=range aria-label="音量" max=100 value="${volume}">${B('mute', '<svg viewBox="0 0 24 24" fill="currentColor"><path d="M2 9h4l6-5v16l-6-5H2Z"/><path class="waves" stroke="currentColor" stroke-width="2" fill="none" stroke-linecap="round" d="M16 8q4 4 0 8M19 5q7 7 0 14"/></svg>', '', '切换静音')}</div>
      </div>
      <div class=art><span hidden class=seekPreview ${bg(id)}></span>
        ${series && j > 1 ? B('prev', I('skip-back'), '', '上一集') : ''}
        ${B('pause', paused ? '<svg viewBox="0 0 32 32"><path d="M6 4Q6 1 9 3L28 14Q31 16 28 18L9 29Q6 31 6 28Z"/></svg>' : '<svg viewBox="0 0 32 32"><rect x="3" y="2" width="10" height="28" rx="2"/><rect x="19" y="2" width="10" height="28" rx="2"/></svg>', 'mainPlay', paused ? '播放' : '暂停')}
        ${canAdvance(id, j) ? B('next', I('skip-forward'), '', '下一集') : ''}
      </div>
      <button class="jumpCue watchCue" data-a=skipCue hidden></button>
      <div class=hudBottom>
        <div class=nowPlaying><div><b>${chapter}${local() ? ' · 本机' : ''}</b><strong>${titles[id]}</strong></div>
        <div class=glass>${B('tools', I('settings'), '', '播放控制') + B('bookmark', I('bookmark'), '', '添加书签') + (series ? B('quick', I('list-video'), '', '快速选集') : '')}</div></div>
        <input class=timeline type=range aria-label="播放进度" max=${dur(id)} value=${time}>
        <div class=times><span class=clock>${clock(time)}</span><span class=remaining>−${clock(dur(id) - time)}</span></div>
      </div></div>`
  }
  function paintRange(input) {
    input.style.setProperty('--played', (100 * input.value) / input.max + '%')
  }
  function setVolume(value) {
    volume = Math.round(value)
    const input = get('.sound input')
    input.value = volume
    get('.sound output').textContent = volume + '%'
    get('.sound').classList.toggle('muted', !volume)
    paintRange(input)
  }
  function updateCue() {
    const button = get('.jumpCue')
    if (!button) return
    const cue = skipCue(
      times[key()],
      dur(id),
      k[id] === 1 ? 0 : eps[id] - seasonBase(eps[id]),
      { ...pref, ...pref.rules[id] },
    )
    paintCue(button, cue, !!skipUndo, skipped, locked)
    return cue
  }
  function jumpCue(cue) {
    if (skipUndo) {
      const t = skipUndo.time
      skipUndo = null
      paused = false
      return scrub(t)
    }
    if (!cue) return
    skipped = cue.name
    skipUndo = { time: times[key()], until: Date.now() + 4200 }
    scrub(cue.to)
  }
  function wake() {
    clearTimeout(hideTimer)
    const screen = get('.player')
    if (!screen) return
    screen.classList.remove('quiet')
    if (!paused && pref.hideControls && pref.gestures)
      hideTimer = setTimeout(() => {
        if (!get('dialog[open]') && !locked) screen.classList.add('quiet')
      }, 4500)
  }
  function gestures() {
    const art = get('.art'),
      surface = get('.player')
    let touch,
      hold,
      singleTap,
      lastTap = 0
    const touches = new Map()
    let pinch = 0
    art.addEventListener('pointerdown', (e) => {
      if (locked || !pref.gestures || e.target.closest('button')) return
      touches.set(e.pointerId, e)
      if (touches.size === 2) {
        clearTimeout(hold)
        clearTimeout(singleTap)
        holdSpeed = false
        touch = null
        const [a, b] = touches.values()
        pinch = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY)
      }
    })
    art.addEventListener('pointermove', (e) => {
      if (!touches.has(e.pointerId)) return
      touches.set(e.pointerId, e)
      if (touches.size === 2 && pinch) {
        const [a, b] = touches.values()
        const diff =
          Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) - pinch
        if (Math.abs(diff) > 20) {
          fillScreen = diff > 0
          surface.classList.toggle('zoom', fillScreen)

          feedback(diff > 0 ? '裁剪填充' : '适应屏幕')
        }
      }
    })
    for (const name of ['pointerup', 'pointercancel'])
      art.addEventListener(name, (e) => touches.delete(e.pointerId))

    function point(e) {
      return innerHeight > innerWidth
        ? { x: e.clientY, y: -e.clientX }
        : { x: e.clientX, y: e.clientY }
    }
    function leftHalf(x) {
      const r = art.getBoundingClientRect()
      return (
        x <
        (innerHeight > innerWidth ? r.top + r.height / 2 : r.left + r.width / 2)
      )
    }
    art.onpointerdown = (e) => {
      if (
        locked ||
        e.target.closest('button') ||
        !pref.gestures ||
        touches.size > 1
      )
        return
      art.setPointerCapture(e.pointerId)
      touch = {
        ...point(e),
        time: times[key()],
        volume,
        brightness,
      }
      hold = setTimeout(() => {
        if (!touch || !art.isConnected) return
        holdSpeed = true
        feedback('临时 2×')
      }, 430)
    }
    art.onpointermove = (e) => {
      if (!touch || holdSpeed) return
      const dx = point(e).x - touch.x,
        dy = touch.y - point(e).y
      if (Math.hypot(dx, dy) < 9) return
      clearTimeout(hold)
      touch.axis ??=
        Math.abs(dx) > Math.abs(dy)
          ? 'x'
          : leftHalf(touch.x)
            ? 'light'
            : 'sound'
      if (touch.axis === 'x') {
        touch.to = Math.max(0, Math.min(dur(id), touch.time + dx * 2))
        get('.seekPreview').hidden = false
        feedback('跳到 ' + clock(touch.to))
      } else if (touch.axis === 'light') {
        brightness = Math.min(100, Math.max(15, touch.brightness + dy / 2))
        surface.style.setProperty('--light', brightness + '%')

        feedback('亮度 ' + Math.round(brightness) + '%')
      } else {
        setVolume(Math.min(100, Math.max(0, touch.volume + dy / 2)))
        feedback('音量 ' + Math.round(volume) + '%')
      }
    }
    art.onpointerup = (e) => {
      get('.seekPreview').hidden = true
      if (!touch) return
      clearTimeout(hold)
      if (holdSpeed || touch.axis) {
        holdSpeed = false
        get('.notice')?.remove()
        if (touch.to != null) scrub(touch.to)
        wake()
      } else if (Date.now() - lastTap < 300) {
        clearTimeout(singleTap)
        lastTap = 0
        const d = leftHalf(point(e).x) ? -1 : 1
        scrub(times[key()] + d * pref.skip)
        feedback((d < 0 ? '后退' : '快进') + pref.skip + ' 秒')
        wake()
      } else {
        lastTap = Date.now()
        singleTap = setTimeout(() => {
          if (surface.classList.contains('quiet')) wake()
          else surface.classList.add('quiet')
        }, 300)
      }
      touch = null
    }
    art.onpointercancel = () => {
      get('.seekPreview').hidden = true
      clearTimeout(hold)
      holdSpeed = false
      touch = null
      get('.notice')?.remove()
    }
    art.oncontextmenu = (e) => e.preventDefault()
    surface.onpointermove = () => {
      if (!pref.gestures) wake()
    }
    wake()
    updateCue()
  }

  function personal() {
    const link = entry(
      '家庭媒体库',
      offline ? 'wifi-off' : 'server',
      offline ? '离线' : '已连接',
    )
    const shelves = [
      ['我的收藏', 'heart', likes.size],
      ['下载', 'circle-arrow-down', saved.size],
      ['观看历史', 'history', history.length],
      ['我的书签', 'bookmark', marks.length],
    ]
    return (
      '<div class=bar><h1>我的</h1>' +
      B('page:设置', I('settings') + '设置', 'gear') +
      '</div>' +
      '<div class=shortcuts>' +
      shelves
        .map(([n, icon, count]) =>
          B(
            'page:' + n,
            I(icon) + '<span>' + count + '</span><strong>' + n + '</strong>',
          ),
        )
        .join('') +
      '</div>' +
      group(entry('播放列表', 'list-video', lists.length + ' 个片单')) +
      '<h2>最近观看</h2>' +
      items(history.slice(0, 3)) +
      '<h2>设备与连接</h2>' +
      group(link)
    )
  }
  function subpage() {
    const head = heading(page)
    if (page === '播放列表') return head + listPage()
    if (page === '设置')
      return (
        head +
        '<div class=caption>观看</div>' +
        group(
          entry(
            '播放',
            'circle-play',
            pref.speed + '× · ' + (pref.auto ? '自动连播' : '单集停止'),
          ),
          entry('字幕与音频', 'captions', pref.sub),
          entry(
            '手势与控制',
            'sliders-horizontal',
            pref.gestures ? '已开启' : '已关闭',
          ),
        ) +
        '<div class=caption>浏览</div>' +
        group(
          entry('外观', 'paintbrush', pref.appearance),
          entry(
            '首页栏目',
            'panels-top-left',
            '显示 ' + (sections.length - pref.hidden.length) + ' 项',
          ),
          entry('媒体库设置', 'library', pref.defaultFilter),
        ) +
        '<div class=caption>设备</div>' +
        group(
          entry('家庭媒体库', 'server', offline ? '离线' : '已连接'),
          entry('关于与诊断', 'info', 'V3'),
        ) +
        '<small class=foot>' +
        (persisted
          ? '偏好自动保存在本机。可在作品详情中单独调整。'
          : '本次打开期间有效，浏览器不允许持久化。') +
        '</small>'
      )
    if (page === '播放')
      return (
        head +
        group(
          toggle('auto', '自动播放下一集', pref.auto),
          select('片头', '片头', skipModes),
          select('片尾', '片尾', skipModes),
          select('默认倍速', 'speed', opts.speed.slice(2)),
          select('续播回退', 'rewind', [0, 5, 10, 30]),
        ) +
        '<small class=foot>首集保留会从每季第 2 集起自动跳过。关闭连播后，看完本集会选中下一集，等待手动播放。</small>'
      )
    if (page === '字幕与音频')
      return (
        head +
        group(
          select('默认音轨', 'track', opts.track.slice(2)),
          select('默认字幕', 'sub', opts.sub.slice(2)),
          select('字幕大小', 'fontSize', ['小', '标准', '大']),
        ) +
        '<p class=subtitleSample>灯塔以南，潮水渐退。</p>'
      )
    if (page === '手势与控制')
      return (
        head +
        group(
          toggle('pref:gestures', '播放手势', pref.gestures),
          toggle('pref:hideControls', '自动隐藏控制栏', pref.hideControls),
          select('快进与快退', 'skip', [5, 10, 15, 30]),
        ) +
        '<p>轻点显示或隐藏控制栏，双击两侧快进或快退，左右滑动预览时间，按住临时两倍速，双指缩放画面。左侧上下滑动调亮度，右侧调音量。</p>'
      )
    if (page === '外观')
      return (
        head +
        group(
          select('外观', 'appearance', ['跟随系统', '浅色', '深色']),
          select('主题色', 'accent', ['薄荷', '天蓝', '琥珀']),
        )
      )
    if (page === '媒体库设置')
      return head + group(select('默认筛选', 'defaultFilter', filters))
    if (page === '关于与诊断')
      return (
        head +
        '<h2>MyMedia · iPhone V3</h2><p>本地交互演示 · ' +
        (offline ? '已离线' : '局域网连接正常') +
        '</p><p>' +
        saved.size +
        ' 个本机副本 · ' +
        queue.size +
        ' 个下载任务</p><p>使用示例数据，不访问实际媒体服务器。</p>'
      )
    if (page === '首页栏目')
      return (
        head +
        '<p>选择要在首页显示的栏目。</p>' +
        group(
          ...pref.order.map(
            (j) =>
              '<div class=copy>' +
              toggle(
                'section:' + j,
                sections[j],
                !pref.hidden.includes(sections[j]),
              ) +
              R('moveSection:' + j + ':-1', 'chevron-up', '上移') +
              R('moveSection:' + j + ':1', 'chevron-down', '下移') +
              '</div>',
          ),
        )
      )
    if (page === '家庭媒体库')
      return (
        head +
        '<div class=caption>当前连接</div>' +
        group(
          entry(
            '家庭 NAS',
            'server',
            offline ? '离线' : '已连接',
            'connectionInfo',
          ),
          entry('下载', 'circle-arrow-down', saved.size + ' 个视频'),
        ) +
        '<p>原型使用本地样例。模拟断网仅影响这个预览窗口。</p>' +
        B('offline', offline ? '重新连接' : '模拟断开连接', 'network')
      )
    if (page === '我的收藏')
      return (
        head +
        (likes.size
          ? grid([...likes])
          : '<p>点作品详情右上角的爱心，即可在这里找到它。</p>')
      )
    if (page === '观看历史')
      return (
        head +
        (history.length
          ? B('clearHistory', '清除历史', 'accent') +
            history
              .map(
                (s) =>
                  '<div class=copy>' +
                  item(...s.split('-').map(Number), 'localPlay:' + s) +
                  R('deleteHistory:' + s, 'x', '删除记录') +
                  '</div>',
              )
              .join('')
          : '<p>还没有观看历史</p>')
      )
    if (page === '我的书签')
      return (
        head +
        (marks
          .map(([s, t], j) => {
            const [m, n] = s.split('-').map(Number)
            return row(
              'mark:' + j,
              'bookmark',
              titles[m],
              episode(m, n) + ' · ' + clock(t),
            )
          })
          .join('') || '<p>播放时轻点右上角的书签，可保存当前时间。</p>')
      )
    if (page === '下载')
      return (
        head +
        jobsView() +
        '<h2>本机可播 · ' +
        saved.size +
        ' 个视频</h2>' +
        (saved.size > 12
          ? '<div class=line>' +
            B('copyPage:-1', '上一页') +
            G +
            (downloadPage + 1) +
            ' / ' +
            Math.ceil(saved.size / 12) +
            G +
            B('copyPage:1', '下一页') +
            '</div>'
          : '') +
        [...saved]
          .reverse()
          .slice(downloadPage * 12, downloadPage * 12 + 12)
          .map((f) => {
            const [s, v] = f.split('/')
            return (
              '<div class=copy>' +
              item(...s.split('-').map(Number), 'localPlay:' + s + ':' + v, v) +
              R('deleteCopy:' + f, 'trash-2', '移除本机副本') +
              '</div>'
            )
          })
          .join('')
      )
  }
  function body() {
    const recent =
      history.find(
        (s) =>
          !hiddenResume.has(+s.split('-')[0]) &&
          times[s] &&
          s === key(+s.split('-')[0], latest[+s.split('-')[0]]),
      ) ||
      all
        .filter(
          (m) =>
            !hiddenResume.has(m) &&
            finished.has(key(m, latest[m])) &&
            suggest(m) !== latest[m],
        )
        .map((m) => key(m, latest[m]))[0] ||
      key(all.find((m) => !hiddenResume.has(m)) ?? 0, 1)
    const top = +recent.split('-')[0]
    if (player) return playerView()
    if (page && !detail) return subpage()
    if (detail) {
      let desc = [
        '海岛邮局即将关闭，林遥收到一封寄自十二年前的信。落款的灯塔，早已沉入海底。',
        '末班列车驶过高架桥，车窗里出现了另一座东京。',
        '一支深空救援队在行星环背面收到了自己的求救信号。',
        '循着祖父的录音，年轻的向导再次走进消失的古道。',
        '跟随巡护员穿过雪线，记录高山深处的四季。',
        '雨季来临，山林深处开出一家只在夜晚营业的旅店。',
        '一档深夜节目，串起六位陌生人的秘密。',
        '从浅海珊瑚到深海峡谷，探寻洋流中的生命。',
        '一张旧底片让尘封的失踪案重回视野。',
      ]
      return (
        hero(id, true) +
        '<div class=line>' +
        B(
          'version',
          I('layers') +
            '版本 · ' +
            (edition() === '自动' && local()
              ? '本机' + file().split('/')[1]
              : edition()),
        ) +
        G +
        B(
          local() ? 'local' : 'download',
          I(local() ? 'circle-check' : 'download') +
            (local() ? '已下载' : '下载'),
        ) +
        B('bookmarkList', I('bookmark') + '书签') +
        '</div>' +
        (finished.has(key())
          ? '<small class=accent>' +
            (missingEpisode(id, eps[id] + 1)
              ? '本集已看完 · 下一集缺失'
              : canAdvance(id, eps[id])
                ? '本集已看完'
                : '已看完') +
            '</small>'
          : '') +
        '<p>' +
        (summary[id]?.[eps[id] - 1] ||
          (k[id] == 1 ? '' : episode(id) + ' · ') + desc[id]) +
        '</p>' +
        (k[id] === 1 ? '' : seasonRow()) +
        '<h2>演职员</h2>' +
        castRail() +
        rail(
          '相似作品',
          all.filter((i) => i != id && k[i] == k[id]),
        )
      )
    }
    if (!tab) {
      const remaining = all.filter(
        (i) => i != top && !hiddenResume.has(i) && times[key(i, latest[i])],
      )
      const parts = [
        () => (remaining.length ? rail('继续观看', remaining, true) : ''),
        () => rail('最近添加', [3, 5, 6, 7, 8]),
        () => {
          const next = all.filter(
            (m) =>
              m !== top && suggest(m) !== latest[m] && !hiddenResume.has(m),
          )
          return next.length
            ? '<h2>接下来观看</h2>' +
                next
                  .map((m) =>
                    item(m, suggest(m), 'localPlay:' + key(m, suggest(m))),
                  )
                  .join('')
            : ''
        },
        () => '<h2>今日播出</h2>' + item(5, 1, 'focus:5:1'),
        () => rail('最近更新', [6, 1, 0]),
        () =>
          '<h2>追番更新</h2>' +
          item(1, 4, 'focus:1:4') +
          item(5, 2, 'focus:5:2'),
        () => (likes.size ? rail('我的收藏', [...likes]) : ''),
      ]
      return (
        hero(top, false) +
        (offline
          ? row('page:家庭媒体库', 'wifi-off', '离线浏览', '查看连接与本机下载')
          : '') +
        (pref.smart != null
          ? rail(
              filters[pref.smart],
              all.filter((m) => {
                return matchFilter(m, pref.smart)
              }),
            )
          : '') +
        pref.pins
          .map((n) => (lists[n] ? rail(lists[n].name, lists[n].ids) : ''))
          .join('') +
        pref.order
          .map((j) => (pref.hidden.includes(sections[j]) ? '' : parts[j]()))
          .join('') +
        B('page:首页栏目', I('sliders-horizontal') + '编辑首页栏目', 'editHome')
      )
    }
    if (tab === 2) return personal()
    const head =
      '<div class=bar><h1>' +
      pages[tab] +
      '</h1>' +
      (tab === 1 ? R('layout', list ? 'grid-2x2' : 'list', '切换布局') : '') +
      '</div>'
    if (tab == 1) {
      let ids = all.filter(
        (i) => (!filter || k[i] === filter) && matchFilter(i),
      )
      if (sort) ids.sort((i, j) => years[j] - years[i])
      return (
        head +
        `<div class=chips>${types.map((t, j) => B('filter:' + j, t, j === filter ? 'on' : '')).join('')}</div>` +
        line(
          B(
            'facet',
            I('sliders-horizontal') +
              (facet ? filters[facet] : '筛选') +
              ' · ' +
              ids.length,
          ),
          B(
            'sort',
            I('arrow-down-wide-narrow') + (sort ? '上映年份' : '最近添加'),
          ),
        ) +
        (list
          ? ids.map((i) => item(i, eps[i], 'open:' + i)).join('')
          : grid(ids))
      )
    }
    return (
      head +
      '<input type=search aria-label="搜索本地片库" placeholder="片名、集号、角色或拼音"><div class=results></div>'
    )
  }
  const items = (keys) =>
      keys
        .map((s) => item(...s.split('-').map(Number), 'localPlay:' + s))
        .join(''),
    get = (x) => el.querySelector(x)
  function results() {
    let aliases = [
      'chaoxilaixin cxlx',
      'dongjingmuse djms',
      'xinghuanzhiwai xhzw',
      'damohuisheng dmhs',
      'xuexianzhishang xxzs',
      'senlinlaike sllk',
      'yexingdiantai yxdt',
      'shenlanzhijing slzj',
      'wududangan wdda',
    ]
    get('.results').innerHTML = searchGroups(aliases)
  }
  function render(y = 0) {
    el.toggleAttribute('data-wide', player)

    el.className =
      (detail || player || (!tab && !page) ? 'scene ' : '') +
      (detail || player || page ? 'deep' : '')
    applyTheme()
    el.innerHTML =
      '<div class=status>9:41' +
      G +
      I('signal') +
      I('wifi') +
      I('battery-full') +
      '</div><div class=scroll>' +
      body() +
      '</div>' +
      (player || detail || page
        ? ''
        : '<nav><div>' +
          ['house', 'library', 'circle-user-round', 'search']
            .map((n, j) =>
              B('tab:' + j, I(n) + pages[j], tab === j ? 'on' : ''),
            )
            .join('') +
          '</div></nav>') +
      '<dialog></dialog>'
    if (!player && !page && !detail && !tab)
      get('.hero').classList.add('compact')
    if (player) {
      get('.scroll').style.padding = 0
      get('.player').style.setProperty(
        '--scene',
        get('.player').style.backgroundImage,
      )
      get('.player').style.backgroundImage = ''
      get('.player').style.setProperty('--light', brightness + '%')
      setVolume(volume)
      paintRange(get('.timeline'))
      gestures()
    }
    get('.scroll').scrollTop = y
    if (get('.results')) {
      get('input').value = q
      results()
    }
    if (get('.epgrid')) mountEpisodes(el, phoneEpisodes())
    el.querySelectorAll('.on,.selected').forEach((b) =>
      b.setAttribute('aria-pressed', 'true'),
    )
  }
  const modal = (t, html) => {
    let d = get('dialog')
    d.innerHTML = line(t, R('dismiss', 'x', '关闭')) + html
    d.open = true
    el.querySelectorAll('.scroll,nav').forEach((a) => (a.inert = true))
    d.querySelector('button').focus({ preventScroll: true })
  }
  function scrub(v) {
    times[key()] = Math.min(dur(id), Math.max(0, v))
    get('.timeline').value = times[key()]
    paintRange(get('.timeline'))
    get('.remaining').textContent = '−' + clock(dur(id) - times[key()])
    get('.clock').textContent = clock(times[key()])
    updateCue()
  }
  el.oninput = (e) => {
    if (player && e.target.type === 'range' && !locked) {
      if (e.target.closest('.sound')) {
        wake()
        return setVolume(+e.target.value)
      }
      skipUndo = null
      scrub(+e.target.value)
      wake()
    } else if (e.target.type === 'search') {
      q = e.target.value
      results()
    }
  }
  el.onchange = (e) => {
    if (e.target.matches('select[aria-label="季"]')) {
      const base = e.target.selectedIndex ? 6 : 0
      eps[id] = seasonBase(suggest(id)) === base ? suggest(id) : base + 1
      return render(get('.scroll').scrollTop)
    }
    if (e.target.dataset.work) {
      const n = e.target.dataset.work
      const table = opts[n] ? pref.works : pref.rules
      const settings = (table[targetId] ??= {})
      if (e.target.value) settings[n] = e.target.value
      else delete settings[n]
      return savePrefs()
    }
    if (get('dialog .estimate')) return estimate()
    const k = e.target.dataset.key
    if (!k) return
    pref[k] = ['skip', 'rewind'].includes(k)
      ? Number(e.target.value)
      : e.target.value
    if (k === 'defaultFilter') facet = filters.indexOf(pref.defaultFilter)
    savePrefs()
    applyTheme()
  }
  el.onkeydown = (e) => {
    if (e.key === 'Escape')
      (
        get('dialog[open] button') || get('[data-a="close"],[data-a="back"]')
      )?.click()
  }
  function unavailable(m = id, j = eps[m]) {
    targetId = m
    targetEp = j
    const fallback = [...saved].find((f) => f.startsWith(key(m, j) + '/'))
    if (fallback)
      return modal(
        '当前版本未下载',
        row(
          'fallback:' + fallback.split('/')[1],
          'play',
          '播放本机版本',
          titles[m] +
            ' · ' +
            episode(m, j) +
            ' · ' +
            fallback.split('/')[1] +
            ' · ' +
            clock(times[key(m, j)] || 0),
        ) + row('local', 'download', '查看下载'),
      )
    return modal(
      '当前版本未下载',
      row(
        'local',
        'circle-arrow-down',
        '查看下载',
        '仅已下载的分集和版本可离线播放',
      ),
    )
  }
  function start(m, j, offset = null, version) {
    if (missingEpisode(m, j)) return modal('缺集', '<p>本集尚未入库。</p>')
    const s = key(m, j)
    if (offline && !saved.has(file(s, version))) return unavailable(m, j)
    if (player) record()
    if (version) versions[s] = version
    hiddenResume.delete(m)
    if (!player || m !== id)
      for (const name of ['speed', 'track', 'sub'])
        opts[name][1] = pref.works[m]?.[name] ?? pref[name]
    locked = false
    holdSpeed = false
    skipped = ''
    skipUndo = null
    playedVersions[s] = edition(s)
    if (!player) {
      fillScreen = false
      pos = get('.scroll').scrollTop
      origin = id
      railPositions = [...el.querySelectorAll('.rail')].map((r) => r.scrollLeft)
    }
    history = [s, ...history.filter((x) => x !== s)]
    id = m
    eps[m] = latest[m] = j
    times[s] = offset ?? Math.max(0, (times[s] || 0) - pref.rewind)
    finished.delete(s)
    player = true
    paused = false
    render()
  }
  el.onclick = (e) => {
    let action = e.target.closest('button')?.dataset.a
    if (!action) return
    let [a, v, val] = action.split(':'),
      i = Number(v),
      y = get('.scroll').scrollTop
    if (player && locked && !['lock', 'close'].includes(a)) return

    if (a === 'mute') {
      wake()
      if (volume) {
        lastVolume = volume
        return setVolume(0)
      }
      return setVolume(lastVolume)
    }
    if (a === 'displayMode') {
      fillScreen = !fillScreen
      get('.player').classList.toggle('zoom', fillScreen)
      wake()
      return feedback(fillScreen ? '裁剪填充' : '适应屏幕')
    }
    if (a === 'lock') {
      locked = !locked
      return render(y)
    }
    if (a === 'tools') return playbackTools()
    if (a === 'skipCue') return jumpCue(updateCue())
    if (a === 'workPrefs') return workSettings(targetId)
    if (a === 'diagnostics')
      return modal(
        '播放信息',
        '<p>' +
          titles[id] +
          ' · ' +
          episode(id) +
          '</p><p>' +
          (file().endsWith('/兼容版') ? '1080p · ' : '4K HDR · ') +
          file().split('/')[1] +
          ' · ' +
          (local() ? '本机' : '局域网直放') +
          '</p><p>' +
          opts.track[1] +
          ' · ' +
          opts.sub[1] +
          ' · ' +
          opts.speed[1] +
          '×</p>',
      )
    if (a === 'sleep')
      return modal(
        '定时关闭',
        ['关闭', '15 分钟', '30 分钟', '本集结束']
          .map((t, j) => row('timer:' + j, 'timer', t))
          .join(''),
      )
    if (a === 'timer') {
      clearTimeout(stopTimer)
      sleepEnd = i === 3
      if (i === 1 || i === 2)
        stopTimer = setTimeout(() => {
          if (player) {
            paused = true
            render()
          }
        }, i * 900000)
      render(y)
      return feedback(
        ['已取消定时', '15 分钟后暂停', '30 分钟后暂停', '本集结束暂停'][i],
      )
    }
    if (a === 'clearWork') {
      delete pref.works[targetId]
      delete pref.rules[targetId]
      savePrefs()
      return workSettings(targetId)
    }
    if (a === 'more') return workActions(id, eps[id], true)
    if (a === 'again') return start(targetId, targetEp, 0)
    if (a === 'favorite')
      likes.has(targetId) ? likes.delete(targetId) : likes.add(targetId)
    if (a === 'watchMenu') return watchMenu()
    if (a === 'markSeen') {
      changeSeen(v)
      render(y)
      return feedback('观看状态已更新')
    }
    if (a === 'hideResume') {
      hiddenResume.add(targetId)
      render(y)
      return feedback('已移出，保留观看历史', 'undoResume:' + targetId)
    }
    if (a === 'undoResume') hiddenResume.delete(i)
    if (a === 'getCopy') return downloadDialog(targetId, targetEp)
    if (a === 'download') return downloadDialog(id, eps[id])
    if (a === 'save') {
      const jobs = downloadPlan()
      for (const f of jobs)
        queue.set(f, {
          percent: 0,
          paused: false,
        })
      render(y)
      return feedback(
        '已加入下载队列 · ' + jobs.length + ' 个',
        'local',
        '查看',
      )
    }
    if (a === 'holdJob') queue.get(v).paused = !queue.get(v).paused
    if (a === 'cancelJob') queue.delete(v)
    if (a === 'addList')
      return modal(
        '加入播放列表',
        lists
          .map((l, n) =>
            row(
              'append:' + n,
              l.ids.includes(targetId) ? 'check' : 'list-video',
              l.name,
              l.ids.includes(targetId) ? '已加入' : '',
            ),
          )
          .join(''),
      )
    if (a === 'append') {
      if (!lists[i].ids.includes(targetId)) lists[i].ids.push(targetId)
      render(y)
      return feedback('已加入「' + lists[i].name + '」')
    }
    if (a === 'pin') {
      pref.pins = pref.pins.includes(i)
        ? pref.pins.filter((n) => n !== i)
        : [...pref.pins, i]
      savePrefs()
    }
    if (a === 'drop') lists[i].ids = lists[i].ids.filter((m) => m !== +val)
    if (a === 'runList' && lists[i].ids.length) {
      listQueue = lists[i].ids.slice(1)
      const m = lists[i].ids[0]
      return start(m, suggest(m))
    }
    if (a === 'facet')
      return modal(
        '筛选',
        filters
          .map((n, j) =>
            row('filterBy:' + j, j === facet ? 'check' : 'circle', n),
          )
          .join('') +
          row(
            'smart',
            'pin',
            pref.smart === facet ? '取消首页固定' : '固定当前筛选到首页',
            filters[facet],
          ),
      )
    if (a === 'smart') {
      pref.smart = pref.smart === facet ? null : facet
      savePrefs()
    }
    if (a === 'filterBy') {
      facet = i
      y = 0
    }
    if (a === 'moveSection') {
      const idx = pref.order.indexOf(i),
        to = idx + Number(val)
      if (to >= 0 && to < pref.order.length) {
        ;[pref.order[idx], pref.order[to]] = [pref.order[to], pref.order[idx]]
        savePrefs()
      }
    }
    if (a === 'pref') {
      pref[v] = !pref[v]
      savePrefs()
      e.target.closest('button').setAttribute('aria-checked', pref[v])
      wake()
      return
    }
    if (a === 'clearRecent') {
      recent = []
      q = ''
    }
    if (a === 'recent') q = recent[i]
    if (a === 'localPlay' && page === '观看历史' && !detail) {
      const [m, n] = v.split('-').map(Number)
      return start(
        m,
        n,
        stops[v] && stops[v] < dur(m) ? stops[v] : null,
        playedVersions[v],
      )
    }
    if (a === 'deleteHistory') history = history.filter((s) => s !== v)
    if (a === 'clearHistory')
      return modal(
        '清除观看历史',
        row('eraseHistory', 'trash-2', '确认清除', '保留观看进度和书签'),
      )
    if (a === 'eraseHistory') history = []
    if (a === 'fallback') return start(targetId, targetEp, null, v)
    if (a === 'prev' && eps[id] > 1) return start(id, eps[id] - 1)
    if (a === 'page' || a === 'focus' || a === 'open') {
      if (get('.results') && q.trim())
        recent = [q.trim(), ...recent.filter((v) => v !== q.trim())].slice(0, 8)
    }

    if (a === 'dismiss') {
      if (player) wake()
      get('dialog').close()
      el.querySelectorAll('[inert]').forEach((a) => (a.inert = false))
      return
    }
    if (a === 'tab') {
      positions[tab] = y
      tab = i
      render(positions[i])
      if (tab === 3) get('input').focus({ preventScroll: true })
      return
    }
    if (a === 'page' || a === 'local' || a === 'open' || a === 'focus') {
      if (player) {
        record()
        eps[id] = suggest(id)
        locked = false
        listQueue = []
        clearTimeout(stopTimer)
        sleepEnd = false
      }
      if (player) {
        player = false
        if (!detail) id = origin
        y = pos
      }
      const destination = a === 'local' ? '下载' : v
      if ((a === 'local' || a === 'page') && page === destination && !detail)
        return render(y)
      stack.push({
        id,
        detail,
        y,
        episode: eps[id],
        page,
        rails: [...el.querySelectorAll('.rail')].map((r) => r.scrollLeft),
      })
      detail = a === 'open' || a === 'focus'
      if (detail) {
        id = i
        eps[id] = +val || suggest(id)
      } else page = destination
      return render()
    }
    if (a === 'back') {
      const prev = stack.pop()
      if (!prev) {
        page = ''
        detail = false
        return render()
      }
      id = prev.id
      detail = prev.detail
      page = prev.page
      eps[id] = detail ? prev.episode : latest[id]
      render(prev.y)
      el.querySelectorAll('.rail').forEach(
        (r, j) => (r.scrollLeft = prev.rails[j] || 0),
      )
      return
    }
    if (a === 'quick') return player ? openPicker() : undefined
    if (a === 'auto' || a === 'section') {
      if (a === 'auto') pref.auto = !pref.auto
      else if (pref.hidden.includes(sections[i]))
        pref.hidden = pref.hidden.filter((n) => n !== sections[i])
      else pref.hidden.push(sections[i])
      savePrefs()
      const control = e.target.closest('button')
      control.setAttribute(
        'aria-checked',
        control.getAttribute('aria-checked') !== 'true',
      )
      return
    }
    if (a === 'person') {
      const [person] = credits[id][i]
      return modal(
        person,
        credits
          .flatMap((members, m) =>
            members
              .filter(([name]) => name === person)
              .map(([, part]) => row('open:' + m, 'film', titles[m], part)),
          )
          .join(''),
      )
    }
    if (a === 'connectionInfo')
      return modal(
        '家庭媒体库',
        '<p>家庭 NAS · nas.local:8787</p><p>当前为本地演示，不会向此地址发送请求。</p>',
      )
    if (a === 'unavailable') return unavailable(...v.split('-').map(Number))
    if (a === 'like') likes.has(id) ? likes.delete(id) : likes.add(id)
    if (a === 'filter') {
      filter = i
      y = 0
    }
    if (a === 'layout') list = !list
    if (a === 'sort') sort = !sort
    if (a === 'offline') offline = !offline
    if (a === 'copyPage')
      downloadPage = Math.max(
        0,
        Math.min(Math.ceil(saved.size / 12) - 1, downloadPage + i),
      )
    if (a === 'deleteCopy') {
      const [s, ver] = v.split('/'),
        [m, j] = s.split('-').map(Number)
      return modal(
        '移除本机副本',
        row(
          'remove:' + v,
          'trash-2',
          titles[m] + ' · ' + episode(m, j) + ' · ' + ver,
          '只移除此副本，保留服务器原文件',
        ),
      )
    }
    if (a === 'remove') {
      saved.delete(v)
      downloadPage = Math.max(
        0,
        Math.min(downloadPage, Math.ceil(saved.size / 12) - 1),
      )
    }
    if (a === 'bookmark') {
      marks.push([key(), times[key()], edition()])
      return modal(
        '已添加书签',
        '<p>' +
          titles[id] +
          ' · ' +
          episode(id) +
          ' · ' +
          clock(times[key()]) +
          '</p>',
      )
    }
    if (a === 'bookmarkList')
      return modal(
        '书签',
        marks
          .map(([s, t], j) =>
            s.startsWith(id + '-')
              ? row(
                  'mark:' + j,
                  'bookmark',
                  episode(id, +s.split('-')[1]) + ' · ' + clock(t),
                )
              : '',
          )
          .join('') || '<p>播放时点书签图标，记下当前时间。</p>',
      )
    if (opts[a]) {
      let [t, c, ...choices] = opts[a]
      if (a === 'version') c = edition()
      return modal(
        t,
        (a === 'version'
          ? '<p>自动优先同剪辑的本机副本，没有副本时优先原盘。</p>'
          : '') +
          choices
            .map((o) =>
              row('set:' + a + ':' + o, o === c ? 'check' : 'circle', o),
            )
            .join(''),
      )
    }
    if (a === 'set') {
      if (v === 'version') versions[key()] = val
      else opts[v][1] = val
    }
    if (['play', 'restart', 'localPlay', 'next', 'mark'].includes(a)) {
      let [m, j] =
        a === 'localPlay' || a === 'mark'
          ? (a === 'mark' ? marks[i][0] : v).split('-').map(Number)
          : a === 'play'
            ? [i, detail ? eps[i] : suggest(i)]
            : [id, eps[id] + (a === 'next' ? 1 : 0)]
      return start(
        m,
        j,
        a === 'mark' ? marks[i][1] : a === 'restart' || a === 'next' ? 0 : null,
        a === 'mark'
          ? marks[i][2]
          : a === 'localPlay'
            ? val || playedVersions[v]
            : val,
      )
    }
    if (a === 'close') {
      record()
      eps[id] = suggest(id)
      locked = false
      holdSpeed = false
      listQueue = []
      clearTimeout(stopTimer)
      sleepEnd = false

      player = false
      y = pos
      if (!detail) id = origin
      render(y)
      el.querySelectorAll('.rail').forEach(
        (r, j) => (r.scrollLeft = railPositions[j] || 0),
      )

      return
    }
    if (a === 'pause') {
      skipUndo = null
      if (times[key()] >= dur(id)) times[key()] = 0
      paused = !paused
    }

    render(y)
  }
  setInterval(() => {
    if (player && skipUndo && Date.now() >= skipUndo.until) {
      skipUndo = null
      updateCue()
    }
    if (
      player &&
      !paused &&
      !get('dialog[open]') &&
      !(skipUndo && skipped === '片尾')
    ) {
      const cue = updateCue()
      if (cue?.auto && !skipUndo && cue.name !== skipped && !locked)
        return jumpCue(cue)
      scrub(times[key()] + (holdSpeed ? 2 : Number(opts.speed[1])))
      if (times[key()] >= dur(id)) {
        paused = true
        if (!sleepEnd && listQueue.length) {
          const m = listQueue.shift()
          return start(m, suggest(m))
        }
        if (
          !sleepEnd &&
          pref.auto &&
          canAdvance(id, eps[id]) &&
          !missingEpisode(id, eps[id] + 1)
        ) {
          if (!available(key(id, eps[id] + 1)))
            return unavailable(id, eps[id] + 1)
          return start(id, eps[id] + 1, 0)
        }
        render()
      }
    }
  }, 1000)
  if (!index && location.hash === '#long') {
    detail = true
    eps[0] = latest[0] = 906
    times['0-906'] = 1102
    history.unshift('0-906')
  }
  render()
  if (!index && location.hash === '#player') start(0, 1, 60)
}
document.querySelectorAll('article').forEach(screen)
function fit() {
  let m = document.querySelector('main')
  m.style.zoom = matchMedia('(max-width:760px),(max-height:520px)').matches
    ? 1
    : Math.min((innerWidth - 42) / 1380, (innerHeight - 36) / 990, 1.15)
}
window.addEventListener('hashchange', () => location.reload())
window.onresize = fit
fit()
