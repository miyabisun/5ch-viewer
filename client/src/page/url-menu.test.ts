import { screen, within } from '@testing-library/svelte'
import { expect, test } from 'vitest'

import {
  $,
  button,
  click,
  found,
  longPress,
  open,
  path,
  press,
  rightClick,
  shown,
  until,
} from '../testing/page'
import { server, type Asked } from '../testing/server'

const CURRENT_FAV = {
  server: 'egg',
  board: 'applism',
  board_name: 'アプリ',
  thread_id: '1771127145',
  title: '【ブルアカ】ブルーアーカイブ -Blue Archive- Part5843',
  res_count: 5,
  read_res: 0,
  rating: 4,
  status: 'active',
  own_res: [],
}

const ALREADY_FAV = {
  server: 'egg',
  board: 'applism',
  board_name: 'アプリ',
  thread_id: '1771127000',
  title: '既存登録済みスレ Part1',
  res_count: 3,
  read_res: 0,
  rating: 2,
  status: 'active',
  own_res: [],
}

const NEXT_URL = 'https://egg.5ch.io/test/read.cgi/applism/1771127146/'
const OTHER_URL = 'ttps://kizuna.5ch.net/iPhone/1771127999/'
const ALREADY_URL = 'https://egg.5ch.io/test/read.cgi/applism/1771127000/'
const SELF_URL = 'https://egg.5ch.io/test/read.cgi/applism/1771127145/'
const NON_5CH_URL = 'https://example.com/article/123'

const THREAD_PATH = `/${CURRENT_FAV.server}/${CURRENT_FAV.board}/${CURRENT_FAV.thread_id}`

const both = ({ method }: Asked) => (method === 'GET' ? [] : { ok: true })

function datResponse() {
  return {
    title: CURRENT_FAV.title,
    res_count: 5,
    read_res: 0,
    status: 'active',
    mosaic_urls: [],
    res: [
      {
        num: 1,
        name: 'iPhone774G </b>(ﾜｯﾁｮｲ 7bb6-83IP [2400::])<b>',
        mail: '',
        date: '2025/01/01(水) 00:00:00.00 ID:TESTID1',
        body: `次スレ候補<br>${NEXT_URL}<br>${NON_5CH_URL}`,
        id: 'TESTID1',
      },
      {
        num: 2,
        name: '名無し',
        mail: '',
        date: '2025/01/01(水) 00:01:00.00 ID:TESTID2',
        body: `&gt;&gt;1 別スレ<br>${OTHER_URL}`,
        id: 'TESTID2',
      },
      {
        num: 3,
        name: '名無し',
        mail: '',
        date: '2025/01/01(水) 00:02:00.00 ID:TESTID1',
        body: `登録済みリンク<br>${ALREADY_URL}`,
        id: 'TESTID1',
      },
      {
        num: 4,
        name: '名無し',
        mail: '',
        date: '2025/01/01(水) 00:03:00.00 ID:TESTID3',
        body: `自分自身<br>${SELF_URL}`,
        id: 'TESTID3',
      },
    ],
  }
}

function setupServer(previewHandlers: Record<string, unknown> = {}) {
  const favs = [CURRENT_FAV, ALREADY_FAV]
  const api = server()
    .on('/api/favorites', ({ method, body }: Asked) => {
      if (method === 'POST') {
        favs.push({
          server: body.server,
          board: body.board,
          board_name: body.board,
          thread_id: body.thread_id,
          title: body.title ?? '',
          res_count: 2,
          read_res: 0,
          rating: body.rating ?? 0,
          status: 'active',
          own_res: [],
        })
        return { ok: true, server: body.server, board: body.board, thread_id: body.thread_id }
      }
      return [...favs]
    })
    .on(/\/api\/favorites\/.+\/dat$/, {
      title: '【ブルアカ】ブルーアーカイブ -Blue Archive- Part5844',
      res_count: 2,
      read_res: 0,
      status: 'active',
      mosaic_urls: [],
      res: [
        {
          num: 1,
          name: '名無し',
          mail: '',
          date: '2025/01/01(水) 01:00:00.00 ID:NEXT1',
          body: '新スレ1レス目',
          id: 'NEXT1',
        },
      ],
    })
    .on(/\/api\/favorites\/egg\/applism\/1771127145\/dat$/, datResponse())
    .on(/\/api\/favorites\/.+\/reload$/, { res_count: 5, read_res: 0, status: 'active' })
    .on(
      /\/api\/threads\/egg\/applism\/1771127146\/preview$/,
      previewHandlers.next ?? {
        server: 'egg',
        board: 'applism',
        thread_id: '1771127146',
        title: '【ブルアカ】ブルーアーカイブ -Blue Archive- Part5844',
        already_favorite: false,
        rating: null,
        archived: false,
      },
    )
    .on(
      /\/api\/threads\/kizuna\/iPhone\/1771127999\/preview$/,
      previewHandlers.other ?? {
        server: 'kizuna',
        board: 'iPhone',
        thread_id: '1771127999',
        title: '全く別の雑談スレ Part1',
        already_favorite: false,
        rating: null,
        archived: false,
      },
    )
    .on(
      /\/api\/threads\/egg\/applism\/1771127000\/preview$/,
      previewHandlers.already ?? {
        server: 'egg',
        board: 'applism',
        thread_id: '1771127000',
        title: ALREADY_FAV.title,
        already_favorite: true,
        rating: 2,
        archived: false,
      },
    )
    .on('/api/ng-ids', both)
    .on(/\/api\/ng-words(\?|$)/, both)
    .on('/api/ng-wacchoi', both)
    .on(/\/api\/boards\/.+\/(id|wacchoi)-search/, [
      {
        thread_id: '1771127145',
        title: CURRENT_FAV.title,
        res: [
          {
            num: 1,
            name: '名無し',
            mail: '',
            date: '2025/01/01(水) 00:00:00.00 ID:TESTID1',
            body: `検索結果内URL ${NEXT_URL}`,
            id: 'TESTID1',
          },
        ],
      },
    ])

  open(api, THREAD_PATH)
  return api
}

test('desktop: right-clicking a high-similarity 5ch URL offers next-thread (keeping rating) and new-thread registration', async () => {
  const api = setupServer()
  await shown(/次スレ候補/)

  const link = await found(`.res[data-res="1"] .body a[href="${NEXT_URL}"]`)
  await rightClick(link)

  const menu = await found('[data-testid="url-menu"]')
  expect($('[data-testid="reply-menu"]')).toBeNull()

  const nextBtn = await until(() => button('次スレとして登録（★4）', menu))
  const newBtn = button('新規スレッドとして登録', menu)
  expect(nextBtn.classList.contains('primary')).toBe(true)
  expect(newBtn.classList.contains('primary')).toBe(false)

  await click(nextBtn)

  await until(() => {
    const posts = api.calls('/api/favorites', 'POST')
    expect(posts).toHaveLength(1)
    expect(posts[0].body).toEqual({
      server: 'egg',
      board: 'applism',
      thread_id: '1771127146',
      title: '【ブルアカ】ブルーアーカイブ -Blue Archive- Part5844',
      rating: 4,
    })
  })

  // Stays on current thread and offers "このスレを開く" after registration.
  expect(path()).toBe(THREAD_PATH)
  await until(() =>
    expect($('[data-testid="url-menu-status"]')?.textContent?.trim()).toBe(
      '次スレとして登録しました（★4）',
    ),
  )

  await click(button('このスレを開く', menu))
  await until(() => expect(path()).toBe('/egg/applism/1771127146'))
  await shown(/新スレ1レス目/)
})

test('low-similarity short/ttps 5ch URL offers only 新規スレッドとして登録 with rating 0', async () => {
  const api = setupServer()
  await shown(/別スレ/)

  const link = await found(
    '.res[data-res="2"] .body a[href="https://kizuna.5ch.net/iPhone/1771127999/"]',
  )
  await rightClick(link)

  const menu = await found('[data-testid="url-menu"]')
  const newBtn = await until(() => button('新規スレッドとして登録', menu))
  expect(newBtn.classList.contains('primary')).toBe(true)
  expect(screen.queryByRole('button', { name: /次スレとして登録/ })).toBeNull()

  await click(newBtn)

  await until(() => {
    const posts = api.calls('/api/favorites', 'POST')
    expect(posts).toHaveLength(1)
    expect(posts[0].body).toEqual({
      server: 'kizuna',
      board: 'iPhone',
      thread_id: '1771127999',
      title: '全く別の雑談スレ Part1',
      rating: 0,
    })
  })
})

test('preview failure still renders a working menu with 新規スレッドとして登録 and common actions', async () => {
  setupServer({
    next: { status: 502, json: { error: 'upstream down' } },
  })
  await shown(/次スレ候補/)

  await rightClick(await found(`.res[data-res="1"] .body a[href="${NEXT_URL}"]`))

  const menu = await found('[data-testid="url-menu"]')
  await until(() =>
    expect($('[data-testid="url-menu-error"]')?.textContent).toContain('upstream down'),
  )
  expect(screen.queryByRole('button', { name: /次スレとして登録/ })).toBeNull()
  expect(button('新規スレッドとして登録', menu)).toBeTruthy()
  expect(button('URL をコピー', menu)).toBeTruthy()
  expect($('a.action', menu)?.getAttribute('href')).toBe(NEXT_URL)
})

test('already-favorite and currently viewed URLs prevent duplicate registration', async () => {
  const api = setupServer()
  await shown(/登録済みリンク/)

  // Already favorite
  await rightClick(await found(`.res[data-res="3"] .body a[href="${ALREADY_URL}"]`))
  const menu1 = await found('[data-testid="url-menu"]')
  await until(() =>
    expect($('[data-testid="url-menu-status"]')?.textContent?.trim()).toBe(
      'お気に入り登録済みです',
    ),
  )
  expect(within(menu1).queryByRole('button', { name: /登録/ })).toBeNull()
  expect(button('このスレを開く', menu1)).toBeTruthy()

  await press('Escape')
  await until(() => expect($('[data-testid="url-menu"]')).toBeNull())

  // Currently viewed thread: does not call preview and shows no register button.
  await rightClick(await found(`.res[data-res="4"] .body a[href="${SELF_URL}"]`))
  const menu2 = await found('[data-testid="url-menu"]')
  await until(() =>
    expect($('[data-testid="url-menu-status"]')?.textContent?.trim()).toBe(
      '現在閲覧中のスレッドです',
    ),
  )
  expect(within(menu2).queryByRole('button', { name: /登録/ })).toBeNull()
  expect(within(menu2).queryByRole('button', { name: 'このスレを開く' })).toBeNull()
  expect(api.calls(/1771127145\/preview/)).toHaveLength(0)
})

test('registration error keeps menu intact and URL をコピー copies href', async () => {
  const api = setupServer()
  api.on('/api/favorites', { status: 500, json: { error: 'db busy' } }, 'POST')
  await shown(/次スレ候補/)

  await rightClick(await found(`.res[data-res="1"] .body a[href="${NEXT_URL}"]`))
  const menu = await found('[data-testid="url-menu"]')
  await click(await until(() => button('新規スレッドとして登録', menu)))

  await until(() => expect($('[data-testid="url-menu-error"]')?.textContent).toContain('db busy'))
  expect($('[data-testid="url-menu"]')).not.toBeNull()

  await click(button('URL をコピー', menu))
  await until(() => expect(navigator.clipboard.writeText).toHaveBeenLastCalledWith(NEXT_URL))
  await until(() => expect($('[data-testid="url-menu"]')).toBeNull())
})

test('mobile: 500ms touch long-press opens url-menu, blocks reply-menu, and prevents trailing synthetic click', async () => {
  setupServer()
  await shown(/次スレ候補/)

  const link = await found(`.res[data-res="1"] .body a[href="${NEXT_URL}"]`)
  await longPress(link)

  await found('[data-testid="url-menu"]')
  expect($('[data-testid="reply-menu"]')).toBeNull()

  // Trailing synthetic click emitted by mobile browsers after long-press must be canceled.
  const syntheticClick = new MouseEvent('click', { bubbles: true, cancelable: true })
  link.dispatchEvent(syntheticClick)
  expect(syntheticClick.defaultPrevented).toBe(true)
})

test('normal left-click on 5ch URL and right-click on non-5ch URL preserve existing behavior', async () => {
  setupServer()
  await shown(/次スレ候補/)

  // Left-click on 5ch URL does not open url-menu and does not cancel navigation.
  const fivechLink = await found(`.res[data-res="1"] .body a[href="${NEXT_URL}"]`)
  const leftClick = new MouseEvent('click', { bubbles: true, cancelable: true })
  fivechLink.dispatchEvent(leftClick)
  expect(leftClick.defaultPrevented).toBe(false)
  expect($('[data-testid="url-menu"]')).toBeNull()

  // Right-click on non-5ch URL opens the normal reply-menu, not url-menu.
  const nonFivechLink = await found(`.res[data-res="1"] .body a[href="${NON_5CH_URL}"]`)
  await rightClick(nonFivechLink)
  await found('[data-testid="reply-menu"]')
  expect($('[data-testid="url-menu"]')).toBeNull()
})

test('works inside anchor tree, ID list, wacchoi list, and ID search modals, and Esc closes only the topmost modal', async () => {
  setupServer()
  await shown(/次スレ候補/)

  // 1. Anchor tree modal
  await click(await found('.anchor[data-anchor="1"]'))
  const anchorLink = await found(`.anchor-node .body a[href="${NEXT_URL}"]`)
  await rightClick(anchorLink)
  await found('[data-testid="url-menu"]')
  await press('Escape')
  await until(() => expect($('[data-testid="url-menu"]')).toBeNull())
  expect($('.anchor-node')).not.toBeNull()
  await press('Escape')
  await until(() => expect($('.anchor-node')).toBeNull())

  // 2. ID list modal
  await click(await found('.res[data-res="1"] .resid'))
  const idListLink = await found(`[data-testid="id-list"] .body a[href="${NEXT_URL}"]`)
  await rightClick(idListLink)
  await found('[data-testid="url-menu"]')
  await press('Escape')
  await until(() => expect($('[data-testid="url-menu"]')).toBeNull())
  expect($('[data-testid="id-list"]')).not.toBeNull()
  await press('Escape')
  await until(() => expect($('[data-testid="id-list"]')).toBeNull())

  // 3. Wacchoi list modal
  await click(await found('.res[data-res="1"] .wacchoi-badge'))
  const wacchoiLink = await found(`[data-testid="wacchoi-list"] .body a[href="${NEXT_URL}"]`)
  await rightClick(wacchoiLink)
  await found('[data-testid="url-menu"]')
  await press('Escape')
  await until(() => expect($('[data-testid="url-menu"]')).toBeNull())
  expect($('[data-testid="wacchoi-list"]')).not.toBeNull()
  await press('Escape')
  await until(() => expect($('[data-testid="wacchoi-list"]')).toBeNull())

  // 4. ID search result modal
  await rightClick(await found('.res[data-res="1"] .resid'))
  await click(button('取得済みスレから検索', await found('[data-testid="id-menu"]')))
  const searchLink = await found(`[data-testid="id-search-result"] .body a[href="${NEXT_URL}"]`)
  await rightClick(searchLink)
  await found('[data-testid="url-menu"]')
  await press('Escape')
  await until(() => expect($('[data-testid="url-menu"]')).toBeNull())
  expect($('[data-testid="id-search-result"]')).not.toBeNull()
})
