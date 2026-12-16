// Both local demos keep completion independent of the last stop time.
function finishedAt(seconds, duration) {
  return seconds >= duration * 0.9
}
// Automatic selection stays within the standard cut. Explicit choices win.
function playbackVersion(choice, hasLocal) {
  if (choice && !choice.startsWith('自动')) return choice
  return !hasLocal('原盘') && hasLocal('兼容版') ? '兼容版' : '原盘'
}
function episodeQuery(query) {
  const match = query
    .trim()
    .match(
      /^(.+?)\s*(?:第\s*(\d+)\s*季\s*|s(\d+)\s*)?(?:第|e|\s)\s*(\d+)\s*集?$/i,
    )
  return (
    match && {
      title: match[1].trim(),
      season: Number(match[2] || match[3] || 0),
      number: Number(match[4]),
    }
  )
}
function skipCue(seconds, duration, number, settings) {
  if (!number) return
  const intro = seconds >= 12 && seconds < 102
  const credits = seconds >= duration - 75 && seconds < duration
  if (!intro && !credits) return
  const name = intro ? '片头' : '片尾'
  const mode = settings?.[name] || '首集保留'
  if (mode === '关闭') return
  return {
    name,
    to: intro ? 102 : duration,
    auto: mode === '自动跳过' || (mode === '首集保留' && number > 1),
  }
}
// Do not fire a long press when the user is scrolling or opening a context menu.
function bindHold(root, selector, open) {
  let timer,
    x,
    y,
    blockUntil = 0
  function cancel() {
    clearTimeout(timer)
  }
  function show(e, target) {
    cancel()
    blockUntil = Date.now() + 550
    open(target, e)
  }
  root.addEventListener('pointerdown', (e) => {
    blockUntil = 0
    cancel()
    const target = e.target.closest(selector)
    if (!target || e.button !== 0) return
    x = e.clientX
    y = e.clientY
    timer = setTimeout(() => show(e, target), 550)
  })
  root.addEventListener('pointermove', (e) => {
    if (Math.hypot(e.clientX - x, e.clientY - y) > 9) cancel()
  })
  for (const event of ['pointerup', 'pointercancel', 'scroll'])
    root.addEventListener(event, cancel, true)
  root.addEventListener('contextmenu', (e) => {
    const target = e.target.closest(selector)
    if (!target) return
    e.preventDefault()
    if (Date.now() >= blockUntil) show(e, target)
  })
  root.addEventListener(
    'click',
    (e) => {
      if (Date.now() < blockUntil && e.target.closest(selector)) {
        e.preventDefault()
        e.stopImmediatePropagation()
      }
    },
    true,
  )
}

const skipModes = ['首集保留', '手动跳过', '自动跳过', '关闭']
function paintCue(button, cue, undo, skipped, locked) {
  button.hidden = locked || (!undo && (!cue || cue.name === skipped))
  if (button.hidden) return
  const label = undo ? '撤销跳过' + skipped : '跳过' + cue.name
  if (button.textContent !== label) button.textContent = label
}
