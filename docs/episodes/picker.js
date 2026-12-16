// Local HTML prototypes share the same episode selection rules.
function mountEpisodes(
  root,
  { count, selected, describe, choose, quick, compact },
) {
  const rail = root.querySelector('.epgrid')
  if (!rail) return
  const bar = root.querySelector('.episodeBar')
  bar.querySelector('.quick').onclick = quick
  const cards = new Map()
  let step, visible, width
  const center = (n) => {
    rail.scrollLeft = (n - 1) * step - (rail.clientWidth - step) / 2
  }
  // Keep only the visible cards and a small buffer in the DOM, even for long seasons.
  function paint() {
    const first = Math.max(1, Math.floor(rail.scrollLeft / step) - 3)
    const last = Math.min(count, first + visible + 8)
    for (const [n, card] of cards) {
      if (n < first || n > last) {
        card.remove()
        cards.delete(n)
      }
    }
    for (let n = first; n <= last; n++) {
      if (cards.has(n)) continue
      const { title, duration, image, status, progress } = describe(n)
      const card = document.createElement('button')
      card.className = 'card' + (n === selected ? ' selected' : '')
      card.dataset.episode = n
      card.setAttribute('aria-pressed', String(n === selected))
      card.style.left = (n - 1) * step + 4 + 'px'
      card.innerHTML =
        '<span class="epStill"><img alt="">' +
        (status ? '<span>' + status + '</span>' : '') +
        (progress ? '<i style="width:' + progress + '%"></i>' : '') +
        '</span><b></b><small></small>'
      const number = '第 ' + n + ' 集'
      card.querySelector('b').textContent = title || number
      card.querySelector('small').textContent = title
        ? number
        : duration + ' 分钟'
      card.title = title ? title + ' · ' + number : number
      card.querySelector('img').src = image
      card.onclick = () => choose(n)
      cards.set(n, card)
      rail.insertBefore(
        card,
        Array.from(rail.children).find((el) => +el.dataset.episode > n) || null,
      )
    }
    for (const b of bar.querySelectorAll('[data-step]')) {
      b.disabled =
        +b.dataset.step < 0
          ? rail.scrollLeft <= 1
          : rail.scrollLeft + rail.clientWidth >= rail.scrollWidth - 1
    }
  }
  function resize() {
    if (!rail.clientWidth || width === rail.clientWidth) return
    width = rail.clientWidth
    visible = compact ? 2 : 5
    step = rail.clientWidth / (compact ? 2.18 : 5)
    rail.replaceChildren()
    cards.clear()
    rail.style.setProperty('--step', step + 'px')
    rail.style.setProperty('--total', count * step + 'px')
    center(selected)
    paint()
  }
  for (const b of bar.querySelectorAll('[data-step]')) {
    b.onclick = () =>
      rail.scrollBy({ left: +b.dataset.step * step * (visible - 1) })
  }
  rail.onscroll = paint
  rail.onkeydown = (e) => {
    if (!['ArrowLeft', 'ArrowRight'].includes(e.key)) return
    e.preventDefault()
    const n = +e.target.dataset.episode + (e.key === 'ArrowRight' ? 1 : -1)
    if (n >= 1 && n <= count) {
      center(n)
      paint()
      cards.get(n).focus({ preventScroll: true })
    }
  }
  resize()
  new ResizeObserver(resize).observe(rail)
}

function episodePicker(
  dialog,
  { count, selected, locate, describe, choose, playing },
) {
  const box = dialog.querySelector('.episodePicker')
  const size = 30
  const pages = Math.ceil(count / size)
  let page = Math.floor((selected - 1) / size),
    reverse = false
  box.innerHTML = `
    <form><input type="text" inputmode="numeric" aria-label="输入集数" placeholder="输入集数 1–${count}" autocomplete="off"><button>直达</button></form>
    <small role="alert"></small>
    <div class="pickTools"><select aria-label="集数范围"></select><button class="order">正序</button><button class="locate">${playing ? '返回播放' : '回到续播集'}</button></div>
    <div class="numbers"></div>
    ${pages > 1 ? '<div class="pickTools"><button class="toSelected">定位所选 · ' + selected + '</button><button class="toLatest">最新 · ' + count + '</button></div>' : ''}
    <small class="pickHint">${playing ? '选集后立即播放' : '选集后查看详情'} · ✓ 已看　↓ 已下载　— 暂不可播</small>`
  const ranges = box.querySelector('select')
  const grid = box.querySelector('.numbers')
  const error = box.querySelector('[role=alert]')
  const input = box.querySelector('input')
  function select(n) {
    if (!Number.isInteger(n) || n < 1 || n > count) {
      error.textContent = '请输入 1 至 ' + count + ' 之间的整数'
      return
    }
    const info = describe(n)
    if (playing && info.blocked) {
      error.textContent = '第 ' + n + ' 集 · ' + info.blocked
      return
    }
    choose(n)
  }
  function draw() {
    error.textContent = ''
    const from = page * size + 1,
      to = Math.min(count, from + size - 1)
    ranges.replaceChildren()
    for (let i = 0; i < pages; i++) {
      const j = reverse ? pages - i - 1 : i
      ranges.add(
        new Option(
          j * size + 1 + '–' + Math.min(count, (j + 1) * size) + ' 集',
          j,
          false,
          j === page,
        ),
      )
    }
    grid.replaceChildren()
    for (let i = 0; i <= to - from; i++) {
      const n = reverse ? to - i : from + i
      const { status, watched, downloaded, blocked, progress } = describe(n)
      const b = document.createElement('button')
      b.dataset.number = n
      b.setAttribute('aria-label', '第 ' + n + ' 集 ' + status)
      b.setAttribute('aria-pressed', String(n === selected))
      b.classList.toggle('blocked', !!blocked)
      b.innerHTML =
        n +
        '<sup>' +
        (blocked ? '—' : (watched ? '✓' : '') + (downloaded ? '↓' : '')) +
        '</sup>' +
        (progress ? '<i style="width:' + progress + '%"></i>' : '')
      b.onclick = () => select(n)
      grid.append(b)
    }
    dialog.scrollTop = 0
  }
  ranges.onchange = () => {
    page = +ranges.value
    draw()
  }
  box.querySelector('.order').onclick = (e) => {
    reverse = !reverse
    e.currentTarget.textContent = reverse ? '倒序' : '正序'
    draw()
  }
  function reveal(n) {
    page = Math.floor((n - 1) / size)
    draw()
    grid.querySelector('[data-number="' + n + '"]').focus()
  }
  if (pages > 1) {
    box.querySelector('.toSelected').onclick = () => reveal(selected)
    box.querySelector('.toLatest').onclick = () => reveal(count)
  }
  box.querySelector('.locate').onclick = locate
  box.querySelector('form').onsubmit = (e) => {
    e.preventDefault()
    const value = input.value.trim()
    select(/^\d+$/.test(value) ? Number(value) : NaN)
  }
  draw()
}
