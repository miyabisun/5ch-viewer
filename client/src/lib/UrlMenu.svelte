<script>
  // Context menu for 5ch thread URLs inside res bodies (PC right-click / mobile 500ms long-press).
  // Fetches preview metadata (DB status + title), offers next-thread registration (preserving the
  // viewed thread's star rating) when title similarity is high, or new-thread registration (rating 0),
  // and keeps external open / copy URL always available.
  import { api } from './api.js'
  import { copyText } from './clipboard.js'
  import { isNextThreadCandidate, isSameThread } from './thread-url.js'
  import Modal from './Modal.svelte'

  let {
    target,
    currentThread,
    onclose,
    onregistered = async () => {},
    onopen = () => {},
  } = $props()

  const isCurrent = $derived(isSameThread(currentThread, target))
  const currentRating = $derived(Number.isInteger(currentThread?.rating) ? currentThread.rating : 0)

  let loading = $state(false)
  let previewError = $state(null)
  let title = $state('')
  let alreadyFavorite = $state(false)
  let archived = $state(false)
  let submitting = $state(null) // 'next' | 'new' | null
  let registeredMode = $state(null) // 'next' | 'new' | null
  let registerError = $state(null)
  let previewSeq = 0

  $effect(() => {
    const t = target
    const current = isSameThread(currentThread, t)
    const seq = ++previewSeq

    previewError = null
    registerError = null
    submitting = null
    registeredMode = null

    if (current) {
      loading = false
      title = currentThread?.title || ''
      alreadyFavorite = true
      archived = false
      return
    }

    loading = true
    title = ''
    alreadyFavorite = false
    archived = false

    api
      .previewThread(t.server, t.board, t.thread_id)
      .then((res) => {
        if (seq !== previewSeq) return
        title = res?.title || ''
        alreadyFavorite = Boolean(res?.already_favorite)
        archived = Boolean(res?.archived)
        loading = false
      })
      .catch((e) => {
        if (seq !== previewSeq) return
        previewError = e?.message || 'スレッド情報の取得に失敗しました'
        loading = false
      })
  })

  const canRegisterNext = $derived(
    !loading &&
      !alreadyFavorite &&
      !registeredMode &&
      !previewError &&
      isNextThreadCandidate({
        currentThread,
        targetThread: target,
        currentTitle: currentThread?.title || '',
        targetTitle: title,
        alreadyFavorite,
      }),
  )

  async function register(mode) {
    if (submitting || alreadyFavorite || registeredMode) return
    submitting = mode
    registerError = null
    const rating = mode === 'next' ? currentRating : 0
    try {
      await api.addFavorite({
        server: target.server,
        board: target.board,
        thread_id: target.thread_id,
        title: title || undefined,
        rating,
      })
      await onregistered()
      registeredMode = mode
      alreadyFavorite = true
    } catch (e) {
      registerError = e?.message || '登録に失敗しました'
    } finally {
      submitting = null
    }
  }

  function openInApp() {
    const ref = {
      server: target.server,
      board: target.board,
      thread_id: target.thread_id,
      title,
    }
    onclose()
    onopen(ref)
  }

  async function copyUrl() {
    const href = target.href
    await copyText(href)
    onclose()
  }
</script>

<Modal {onclose}>
  {#snippet header()}
    <div class="menu-title">{title || '5ch スレッド'}</div>
  {/snippet}

  <div class="menu url-menu" data-testid="url-menu">
    <div class="menu-url">{target.href}</div>

    {#if loading}
      <p class="url-status" data-testid="url-menu-status" role="status">スレッド情報を取得中…</p>
    {:else if isCurrent}
      <p class="url-status" data-testid="url-menu-status" role="status">現在閲覧中のスレッドです</p>
    {:else if registeredMode}
      <p class="url-status" data-testid="url-menu-status" role="status">
        {#if registeredMode === 'next'}
          {currentRating > 0
            ? `次スレとして登録しました（★${currentRating}）`
            : '次スレとして登録しました'}
        {:else}
          新規スレッドとして登録しました
        {/if}
      </p>
      <button class="action primary" type="button" onclick={openInApp}>このスレを開く</button>
    {:else if alreadyFavorite}
      <p class="url-status" data-testid="url-menu-status" role="status">
        {archived ? 'アーカイブ済みです' : 'お気に入り登録済みです'}
      </p>
      <button class="action primary" type="button" onclick={openInApp}>このスレを開く</button>
    {:else}
      {#if previewError}
        <p class="url-error error" data-testid="url-menu-error" role="alert">
          スレッド情報の取得に失敗しました: {previewError}
        </p>
      {/if}
      <div class="section-label">登録</div>
      {#if canRegisterNext}
        <button
          class="action primary"
          type="button"
          disabled={submitting !== null}
          onclick={() => register('next')}
        >
          {#if submitting === 'next'}
            登録中…
          {:else}
            {currentRating > 0 ? `次スレとして登録（★${currentRating}）` : '次スレとして登録'}
          {/if}
        </button>
        <button
          class="action"
          type="button"
          disabled={submitting !== null}
          onclick={() => register('new')}
        >
          {submitting === 'new' ? '登録中…' : '新規スレッドとして登録'}
        </button>
      {:else}
        <button
          class="action primary"
          type="button"
          disabled={submitting !== null}
          onclick={() => register('new')}
        >
          {submitting === 'new' ? '登録中…' : '新規スレッドとして登録'}
        </button>
      {/if}
    {/if}

    {#if registerError}
      <p class="url-error error" data-testid="url-menu-error" role="alert">{registerError}</p>
    {/if}

    <div class="section-label">リンク</div>
    <a class="action" href={target.href} target="_blank" rel="noopener noreferrer" onclick={onclose}
      >リンクを開く</a
    >
    <button class="action" type="button" onclick={copyUrl}>URL をコピー</button>
  </div>
</Modal>

<style>
  .url-menu {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
    min-width: min(18rem, 100%);
  }
  .menu-title {
    font-weight: 600;
    word-break: break-word;
    font-size: 14px;
  }
  .menu-url {
    font-size: 12px;
    color: var(--muted);
    word-break: break-all;
    margin-top: 4px;
  }
  .url-status {
    margin: 4px 0 0;
    font-size: 14px;
    color: var(--muted);
  }
  .url-error {
    margin: 4px 0 0;
    font-size: 14px;
    word-break: break-word;
  }
</style>
