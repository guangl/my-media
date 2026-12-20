const assert = require('node:assert/strict')
const { resolve } = require('node:path')
const { pathToFileURL } = require('node:url')
const { chromium } = require('playwright-core')

const url = (file) => pathToFileURL(resolve(__dirname, '../docs', file)).href
async function phone(page) {
  await page.setViewportSize({ width: 375, height: 812 })
  await page.goto(url('iPhone-V1.html'))
  const app = page.locator('article').first()
  await page.setViewportSize({ width: 1440, height: 1030 })
  const right = page.locator('article').last()
  await right.locator('[data-a="page:首页栏目"]').click()
  const anime = right.locator('[data-a="section:5"]')
  await anime.click()
  assert.equal(await app.locator('[data-a="focus:1:4"]').count(), 0)
  await anime.click()
  assert.equal(await app.locator('[data-a="focus:1:4"]').count(), 1)
  await page.setViewportSize({ width: 375, height: 812 })
  const click = (a) =>
    app
      .locator('[data-a="' + a + '"]')
      .first()
      .click()
  const text = (selector) => app.locator(selector).innerText()
  await click('open:0')
  assert.equal(await text('.epgrid .selected b'), '灯塔以南')
  assert.equal(await text('.epgrid .selected small'), '第 4 集')
  assert.ok(
    await app
      .locator('.castRail')
      .evaluate(
        (r) =>
          r.scrollWidth > r.clientWidth &&
          r.firstElementChild.offsetTop === r.lastElementChild.offsetTop,
      ),
  )
  await click('person:5')
  assert.match(await text('dialog'), /赵远.*编剧/s)
  await click('dismiss')
  await app.locator('[data-episode="5"]').click()
  assert.match(await text('.primary'), /播放 第 5 集/)
  assert.equal(await app.locator('.player').count(), 0)
  await click('play:0')
  assert.match(await text('.player'), /第 5 集/)
  await click('close')
  await app.locator('[data-episode="4"]').click()
  assert.match(await text('.primary'), /18:22/)
  await click('restart')
  await click('pause')
  assert.match(await text('.clock'), /^00:0/)
  await page.mouse.dblclick(184, 630)
  await click('bookmark')
  await click('dismiss')
  await click('close')
  await app.locator('[data-episode="3"]').click()
  await click('bookmarkList')
  await click('mark:0')
  assert.match(await text('.player'), /第 4 集/)
  assert.match(await text('.clock'), /^00:1/)
  await click('close')
  await click('download')
  await click('save')
  await click('local')
  await app.locator('[data-a="holdJob:0-4/原盘"]').click()
  await app.locator('[data-a="holdJob:0-4/原盘"]').click()
  await click('back')
  await app
    .getByText('已下载', { exact: true })
    .first()
    .waitFor({ timeout: 8000 })
  await click('back')
  assert.deepEqual((await app.locator('nav button').allTextContents()).map((label) => label.trim()), ['首页', '我的', '搜索'])
  assert.equal(await app.locator('[data-a="local"], [data-a="page:观看历史"]').count(), 0)
  await click('tab:1')
  assert.doesNotMatch(await text('.scroll'), /观看历史|最近观看/)
  await click('page:家庭媒体库')
  await click('offline')
  await click('page:下载')
  await click('localPlay:0-4:原盘')
  await click('next')
  assert.match(await text('dialog'), /未下载/)
  await click('dismiss')
  await click('close')
  await click('back')
  await click('back')
  await click('tab:0')
  await click('open:0')
  await click('version')
  await click('set:version:兼容版')
  assert.match(await text('.primary'), /未下载/)
  await page.reload()
  const settings = async () => {
    await click('tab:1')
    await click('page:设置')
  }
  await settings()
  await click('page:播放')
  await click('auto')
  assert.doesNotMatch(await text('.scroll'), /观看完成比例/)
  assert.equal(await text('.bar h2'), '播放')
  await app.getByLabel('默认倍速').selectOption('1.5')
  await click('back')
  await click('page:手势与控制')
  await app.getByLabel('快进与快退').selectOption('15')
  await click('back')
  await click('page:外观')
  await app.getByLabel('外观').selectOption('浅色')
  await click('back')
  await click('page:首页栏目')
  await click('section:5')
  await click('back')
  assert.equal(await text('.bar h2'), '设置')
  await page.reload()
  assert.ok(await app.evaluate((el) => el.classList.contains('light')))
  assert.equal(await app.locator('[data-a="focus:1:4"]').count(), 0)
  await click('play:0')
  await click('tools')
  assert.equal(await text('[data-a="speed"]'), '1.5×')
  await click('speed')
  await click('set:speed:2')
  await page.mouse.dblclick(184, 630)
  assert.match(await text('.clock'), /18:3|18:4/)
  await click('close')
  await click('play:0')
  await click('tools')
  assert.equal(await text('[data-a="speed"]'), '1.5×')
  await click('dismiss')
  await app.locator('.timeline').fill('2700')
  await app.locator('[aria-label="播放"]').waitFor()
  assert.match(await text('.player'), /第 4 集/)
  await click('close')
  await click('open:0')
  assert.match(await text('.primary'), /第 5 集/)
  await page.reload()
  await settings()
  await click('page:播放')
  await click('auto')
  await click('back')
  await click('page:首页栏目')
  await click('section:5')
  await click('back')
  await click('back')
  await click('tab:0')
  await click('localPlay:1-3')
  assert.match(await text('.player'), /第 3 集.*东京暮色/s)
  await app.locator('.timeline').fill('1440')
  await app.locator('.player b').filter({ hasText: '第 4 集' }).waitFor()
  await click('close')
  await click('focus:1:4')
  assert.match(await text('.selected'), /第 4 集/)
  await click('back')
  assert.ok((await app.locator('.scroll').evaluate((el) => el.scrollTop)) > 0)
  await click('open:0')
  await click('play:0')
  await app.locator('input.timeline').fill('2700')
  await app.locator('.player b').filter({ hasText: '第 5 集' }).waitFor()
  assert.match(await text('.player'), /第 5 集/)
  await click('close')
  await click('back')
}
async function mac(page) {
  await page.clock.install()
  await page.setViewportSize({ width: 1360, height: 900 })
  const home = url('macOS-V3/index.html')
  await page.goto(home)
  const click = (s) => page.locator(s).first().click()
  const label = (t) => page.getByText(t, { exact: true }).first().click()
  const text = (s) => page.locator(s).first().innerText()
  const close = () => click('[title="退出播放"]')
  await click('[onclick="resumeVideo(1)"]')
  assert.match(await text('.player'), /第 8 集/)
  await close()
  await page.goto(home + '#series')
  await page.waitForSelector('.epgrid')
  assert.equal(await text('.epgrid .selected b'), '葬送的芙莉莲')
  assert.equal(await text('.epgrid .selected small'), '第 8 集')
  await page.locator('[data-episode="9"]').click()
  assert.match(await text('.primary'), /播放 第 9 集/)
  assert.equal(await page.locator('.player').count(), 0)
  await page.locator('[data-episode="8"]').click()
  await label('从头播放')
  assert.match(await text('time'), /^00:0/)
  await page.locator('.timeline input').fill('1440')
  assert.match(await text('.player'), /第 9 集/)
  await close()
  await click('aside [onclick*="观看历史"]')
  await click('.jump')
  assert.match(await text('.player'), /第 9 集/)
  await close()
  await click('aside [onclick*="我的书签"]')
  await page.locator('.jump').nth(1).click()
  assert.match(await text('.player'), /第 8 集/)
  assert.match(await text('time'), /^10:1/)
  await close()
  await click('aside [onclick*="下载"]')
  await click('.jump')
  assert.match(await text('.player'), /本机/)
  await close()
  await click('footer button')
  await label('断开连接')
  await click('.jump')
  await click('[title="下一集"]')
  assert.match(await text('dialog'), /当前版本未下载/)
  await label('查看下载')
  assert.equal(await page.locator('.player').count(), 0)
  await click('aside [onclick*="首页"]')
  await click('[onclick="showEpisode(1,9)"]')
  assert.match(await text('.selected'), /第 9 集/)
  assert.match(await text('.primary'), /未下载/)
  await label('播放信息')
  await page
    .locator('select[aria-label="播放版本"]')
    .selectOption({ label: '兼容版' })
  await click('aside [onclick*="首页"]')
  await click('[onclick="showEpisode(4,127)"]')
  assert.match(await text('.primary'), /等待入库/)
  assert.ok(await page.locator('.primary').isDisabled())
  await page.reload()
  await click('aside [onclick*="首页"]')
  await click('[onclick="resumeVideo(1)"]')
  await page.locator('.timeline input').fill('1440')
  assert.match(await text('.player'), /第 9 集/)
  await close()
  await click('aside [onclick*="首页"]')
  await click('[onclick="showEpisode(1,9)"]')
  await click('article [onclick="download([workId])"]')
  await page
    .locator('dialog select[aria-label="版本"]')
    .selectOption({ label: '兼容版' })

  assert.equal(await page.locator('dialog input[type=checkbox]').count(), 0)
  assert.match(await text('dialog'), /自动附带/)
  await label('开始下载')
  for (let tick = 0; tick < 5; tick++) await page.clock.fastForward(3500)
  assert.match(await text('article'), /第 9 集 · 兼容版/)
  await page
    .getByRole('button', { name: /葬送的芙莉莲.*第 9 集.*兼容版.*本机可播/ })
    .click({ timeout: 4000 })
  assert.match(await text('.player'), /第 9 集.*本机/s)
  await close()
  await click('footer button')
  await label('断开连接')
  await click('aside [onclick*="首页"]')
  await click('[onclick="showEpisode(1,9)"]')
  await label('播放信息')
  assert.match(await text('article'), /兼容版 · 本机/)
  await page.getByLabel('播放版本').selectOption({ label: '导演剪辑版' })
  assert.match(await text('.primary'), /未下载/)
  await page
    .locator('select[aria-label="播放版本"]')
    .selectOption({ label: '原盘' })
  assert.match(await text('.primary'), /未下载/)
  await page
    .locator('select[aria-label="播放版本"]')
    .selectOption({ label: '兼容版' })
  await click('.primary')
  assert.match(await text('.player'), /本机/)
  await close()
  await click('aside [onclick*="设置"]')
  for (const pane of [
    '外观与主题',
    '首页与媒体库',
    '字幕与音频',
    '设备与连接',
    '操作与快捷键',
    '播放',
  ]) {
    await page.locator('aside').getByText(pane, { exact: true }).click()
    assert.equal(await page.locator('article .prefs').count(), 1)
    assert.doesNotMatch(
      await text('article'),
      /观看完成比例|硬件加速|内存缓冲上限|自动匹配帧率|同时下载任务数|排除评论音轨/,
    )
  }
  await click('[aria-label="自动播放下一集"]')
  await label('返回 MyMedia')
  await click('aside [onclick*="下载"]')
  await click('.jump')
  await page.locator('.timeline input').fill('1440')
  assert.match(await text('.player'), /第 8 集/)
  assert.equal(await page.locator('dialog[open]').count(), 0)
  assert.equal(await page.locator('.play').getAttribute('aria-label'), '播放')
}
async function longSeries(page) {
  for (const mobile of [true, false]) {
    await page.setViewportSize(
      mobile ? { width: 375, height: 812 } : { width: 1360, height: 900 },
    )
    await page.goto(
      url(mobile ? 'iPhone-V1.html' : 'macOS-V3/index.html') + '#long',
    )
    const root = mobile ? page.locator('article').first() : page.locator('body')
    const click = (s) => root.locator(s).first().click()
    const selected = async (n) => {
      const card = root.locator(
        '[data-episode="' + n + '"][aria-pressed="true"]',
      )
      await card.waitFor()
      assert.ok(
        await card.evaluate((e) => {
          const a = e.getBoundingClientRect(),
            b = e.parentNode.getBoundingClientRect()
          return a.left >= b.left - 1 && a.right <= b.right + 1
        }),
      )
      assert.ok((await root.locator('.epgrid button').count()) < 20)
    }
    const jump = async (n) => {
      await root.getByLabel('输入集数').fill(String(n))
      await click('.episodePicker form button')
    }
    const initial = mobile ? 900 : 126
    await selected(initial)
    await click('.quick')
    await jump(1025)
    assert.match(await root.locator('[role=alert]').innerText(), /1024/)
    await jump(513)
    assert.match(await root.locator('.primary').innerText(), /缺集/)
    await click('.quick')
    await click('.locate')
    await selected(initial)
    await click('.quick')
    const range = root.getByLabel('集数范围')
    const before = await range.inputValue()
    await click('.order')
    assert.equal(await range.inputValue(), before)
    await click('.toLatest')
    assert.equal(await range.inputValue(), '34')
    await click('.toSelected')
    assert.equal(await range.inputValue(), before)
    await range.selectOption('34')
    assert.equal(
      await root.locator('.numbers button').first().innerText(),
      '1024',
    )
    await click('[data-number="1024"]')
    await selected(1024)
    assert.equal(await root.locator('.player').count(), 0)
    await click('.quick')
    await jump(901)
    await selected(901)
    await click('.primary')
    assert.match(await root.locator('.player').innerText(), /第 901 集/)
    if (mobile) await click('[data-a=quick]')
    else {
      await click('.player [title="选集"]')
      assert.doesNotMatch(
        await root.locator('.player .rail').innerText(),
        /章节|跳转时间/,
      )
      await root
        .locator('.player')
        .getByRole('button', { name: '快速选集', exact: true })
        .click()
    }
    await jump(513)
    assert.match(await root.locator('[role=alert]').innerText(), /缺集/)
    await jump(902)
    assert.match(await root.locator('.player').innerText(), /第 902 集/)
    await click(mobile ? '[data-a=close]' : '[title="退出播放"]')
    await selected(902)
    if (mobile) {
      await root.getByLabel('季', { exact: true }).selectOption({ index: 0 })
      await selected(1)
      await root.getByLabel('季', { exact: true }).selectOption({ index: 1 })
      await selected(902)
    } else {
      await click('[data-step="-1"]')
      await root.locator('[data-episode="898"]').click()
      await selected(898)
      await click('article [onclick="download([workId])"]')
      await page.getByLabel('下载范围').selectOption({ label: '整季' })
      await page.getByText('开始下载', { exact: true }).click()
      assert.equal(await page.locator('article progress').count(), 20)
      await page.getByLabel('下载分页').first().selectOption({ index: 51 })
      assert.equal(await page.locator('article progress').count(), 4)
    }
  }
}
async function phoneFlows(page) {
  await page.clock.install()
  await page.setViewportSize({ width: 375, height: 812 })
  await page.goto(url('iPhone-V1.html'))
  const root = page.locator('article').first()
  const act = (a) =>
    root
      .locator('[data-a="' + a + '"]')
      .first()
      .click()
  const text = (s) => root.locator(s).first().innerText()
  const menu = () => root.locator('.wide').first().click({ button: 'right' })
  await menu()
  await act('hideResume')
  assert.equal(await root.locator('[data-a="localPlay:1-3"]').count(), 0)
  await act('undoResume:1')
  await menu()
  await act('addList')
  await act('append:0')
  await act('tab:1')
  await act('page:播放列表')
  await act('pin:0')
  await act('back')
  await act('tab:0')
  assert.match(await text('.scroll'), /周末放映/)
  await act('tab:2')
  const search = root.locator('input[type=search]')
  await search.fill('灯塔以南')
  assert.match(await text('.results'), /第 4 集/)
  await search.fill('潮汐来信 900')
  await act('focus:0:906')
  assert.match(await text('.primary'), /第 900 集/)
  await act('back')
  assert.equal(await search.inputValue(), '潮汐来信 900')
  await search.fill('顾岚')
  assert.match(await text('.results'), /许棠/)
  await search.fill('星野晴')
  assert.match(await text('.results'), /人物/)
  await act('tab:0')
  await act('play:0')
  await act('pause')
  await act('tools')
  await act('sub')
  await act('set:sub:关闭')
  await act('tools')
  assert.doesNotMatch(
    await text('dialog'),
    /恢复全局|片头与片尾|记住本作品|章节|跳转|时间（秒）/,
  )
  await act('dismiss')
  const time = root.locator('input.timeline')
  await time.fill('30')
  for (const [width, height] of [
    [375, 812],
    [844, 390],
    [568, 320],
    [375, 812],
  ]) {
    await page.setViewportSize({ width, height })
    const bounds = await root
      .locator('.player')
      .evaluate((e) => [e.clientWidth, e.clientHeight])
    assert.deepEqual(bounds, [Math.max(width, height), Math.min(width, height)])
    assert.equal(await time.inputValue(), '30')
    assert.equal(await text('.watchCue'), '跳过片头')
  }
  await root.getByLabel('音量', { exact: true }).fill('35')
  assert.equal(await text('.sound output'), '35%')
  await act('mute')
  assert.equal(await text('.sound output'), '0%')
  assert.equal(await time.inputValue(), '30')
  await act('skipCue')
  assert.equal(await time.inputValue(), '102')
  await act('skipCue')
  assert.equal(await time.inputValue(), '30')
  await act('close')
  await act('open:0')
  await act('more')
  await act('workPrefs')
  await root.locator('[data-work=sub]').selectOption('关闭')
  await root.locator('[data-work="片头"]').selectOption('手动跳过')
  await act('dismiss')
  await act('back')
  await act('play:0')
  await act('tools')
  await act('sub')
  assert.equal(
    await root.locator('[data-a="set:sub:关闭"] svg circle').count(),
    0,
  )
  assert.equal(
    await root.locator('[data-a="set:sub:简体中文"] svg circle').count(),
    1,
  )
  await act('dismiss')
  await act('lock')
  assert.ok(!(await root.locator('[data-a=next]').isVisible()))
  await act('lock')
  await act('pause')
  await root.locator('input.timeline').fill('2550')
  await act('close')
  await act('open:0')
  assert.match(await text('.primary'), /第 5 集/)
  await act('download')
  assert.equal(await root.locator('dialog input[type=checkbox]').count(), 0)
  assert.match(await text('dialog'), /自动附带/)
  await root.getByLabel('下载范围').selectOption({ label: '整季' })
  await root.getByLabel('下载版本').selectOption({ label: '兼容版' })
  await act('save')
  await act('back')
  for (let j = 0; j < 16; j++) await page.clock.fastForward(1000)
  await act('tab:1')
  await act('page:家庭媒体库')
  await act('offline')
  await act('back')
  await act('tab:0')
  await act('open:0')
  await root.locator('.primary').click()
  assert.equal(await root.locator('dialog[open]').count(), 0)
  await act('tools')
  await act('diagnostics')
  assert.match(await text('dialog'), /兼容版.*本机/)
  await act('dismiss')
  assert.match(await text('.player'), /本机/)
  await act('close')
}
async function macFlows(page) {
  await page.clock.install()
  await page.setViewportSize({ width: 1360, height: 900 })
  await page.goto(url('macOS-V3/index.html'))
  const click = (s) => page.locator(s).first().click()
  const label = (t) => page.getByText(t, { exact: true }).first().click()
  const text = (s) => page.locator(s).first().innerText()
  await page.locator('[data-work="1"]').first().click({ button: 'right' })
  await label('移出继续观看')
  await label('撤销')
  await click('[onclick="resumeVideo(1)"]')
  await click('.player [title="更多控制"]')
  assert.doesNotMatch(await text('.player .rail'), /章节|跳转|时间（秒）/)
  await click('[title="关闭面板"]')
  await click('[title="锁定控件"]')
  await page.keyboard.press('n')
  await page.keyboard.press('Shift+ArrowRight')
  assert.match(await text('.player'), /第 8 集/)
  await click('[title="锁定控件"]')
  await click('[title="字幕"]')
  await page
    .getByLabel('字幕轨', { exact: true })
    .selectOption({ label: '关闭' })
  await click('[title="关闭面板"]')
  await click('[title="字幕"]')
  assert.equal(
    await page.getByLabel('字幕轨', { exact: true }).inputValue(),
    '关闭',
  )
  assert.doesNotMatch(await text('.rail'), /设为本作品偏好|恢复全局偏好/)
  await click('[title="关闭面板"]')
  await page.locator('.timeline input').fill('1380')
  await click('[title="退出播放"]')
  await click('[onclick="go(\'作品详情\',1)"]')
  assert.match(await text('.primary'), /第 9 集/)
  await click('[title="更多操作"]')
  await click('[title="作品播放偏好"]')
  await page
    .locator('dialog select[aria-label="字幕"]')
    .selectOption({ label: '关闭' })
  await click('dialog [title="关闭"]')
  await click('.primary')
  await click('[title="字幕"]')
  assert.equal(
    await page.getByLabel('字幕轨', { exact: true }).inputValue(),
    '关闭',
  )
  await click('[title="退出播放"]')
  await page.reload()
  await click('[onclick="resumeVideo(1)"]')
  await click('[title="字幕"]')
  assert.equal(
    await page.getByLabel('字幕轨', { exact: true }).inputValue(),
    '关闭',
  )
  await click('[title="退出播放"]')
  await click('[onclick="go(\'作品详情\',1)"]')
  await click('[title="更多操作"]')
  await click('[title="作品播放偏好"]')
  await label('恢复全局偏好')
  await click('dialog [title="关闭"]')
  await page.locator('header input').fill('凡人修仙传 900')
  await click('[onclick="showEpisode(4,900,1)"]')
  assert.match(await text('.primary'), /第 900 集/)
  await click('article [onclick="download([workId])"]')
  await label('开始下载')
  await click('aside [onclick*="首页"]')
  for (let j = 0; j < 6; j++) await page.clock.fastForward(3500)
  await click('aside [onclick*="下载"]')
  assert.match(await text('article'), /第 900 集.*本机可播/)
  await page.goto(url('macOS-V3/index.html') + '#cast')
  assert.ok(
    await page
      .locator('.castRail')
      .evaluate(
        (r) =>
          r.children.length > 1 &&
          r.firstElementChild.offsetTop === r.lastElementChild.offsetTop,
      ),
  )
  await page.locator('.castMember button').first().click()
  assert.match(await text('article .face h1'), /种崎敦美/)
}

async function mediaDetails(page) {
  await page.setViewportSize({ width: 1440, height: 970 })
  await page.goto(url('apple-media/index.html'))
  for (const device of ['iPhone', 'MacBook']) {
    await page.getByRole('button', { name: device, exact: true }).click()
    const app = page.frameLocator('iframe[title="' + device + '"]')
    await app.locator('.followArtist').click()
    await app.locator('.profileCover').first().click()
    await app.locator('.recordSongs').waitFor()
    assert.equal(await app.locator('.recordSongs .playLine').count(), 8)
    await app.locator('.recordSongs .playLine').nth(6).click()
    await app.getByRole('button', { name: '下一首', exact: true }).click()
    assert.equal(await app.locator('.songHead h1').innerText(), '黎明之前')
    await app.locator('.windowTop button').first().click()
    await app.locator('.profileBar button').first().click()
    assert.equal(await app.locator('.followArtist').innerText(), '已关注')
  }
}

async function run() {
  const browser = await chromium.launch({
    channel: process.env.CHROME_CHANNEL || 'chrome',
  })
  try {
    for (const test of [mediaDetails, phoneFlows, macFlows, phone, mac, longSeries]) {
      const page = await browser.newPage({ reducedMotion: 'reduce' })
      page.setDefaultTimeout(3500)
      const errors = []
      page.on('pageerror', (err) => {
        console.error(err.message)
        errors.push(err.message)
      })
      await test(page)
      assert.deepEqual(errors, [])
      console.log(test.name + ' passed')
      await page.close()
    }
  } finally {
    await browser.close()
  }
}
run().catch((error) => {
  console.error(error)
  process.exitCode = 1
})
