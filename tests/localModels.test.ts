// Unit tests for the local speech models registry and its chain rungs.
// Run: npx esbuild tests/localModels.test.ts --bundle --platform=node --format=esm --packages=external --external:electron --outfile=.tmp/localModels.test.mjs && node .tmp/localModels.test.mjs
//
// `tts.ts` reaches for `window.coder` at module scope, so the shell is stubbed
// before the modules are imported dynamically, the same way the other DOM-free
// tests in this folder do it.

interface StubWindow {
  coder?: Record<string, unknown>
}

const stub: StubWindow = {
  coder: new Proxy({}, { get: () => () => undefined }) as Record<string, unknown>,
}
;(globalThis as unknown as { window: StubWindow }).window = stub

let failed = 0
function check(name: string, cond: boolean, extra?: unknown) {
  if (cond) {
    console.log(`  ✅ ${name}`)
  } else {
    failed++
    console.error(`  ❌ ${name}`, extra ?? '')
  }
}

async function main() {
  const lm = await import('../src/lib/localModels.ts')
  const { buildTtsChain } = await import('../src/lib/tts.ts')
  const { DEFAULT_LOCAL_MODELS, localBaseUrl, normalizeLocalModels } = lm

  console.log('1) آدرس واحد سرور محلی:')
  check('پورت پیش‌فرض ۸۰۰۰', localBaseUrl(8000) === 'http://127.0.0.1:8000', localBaseUrl(8000))
  check('پورت دلخواه رعایت می‌شود', localBaseUrl(8123) === 'http://127.0.0.1:8123')

  console.log('2) نرمال‌سازی تنظیمات:')
  check('ورودی خالی → پیش‌فرض', normalizeLocalModels(undefined).port === DEFAULT_LOCAL_MODELS.port)
  check('پورت نامعتبر رد می‌شود', normalizeLocalModels({ port: 70000 }).port === DEFAULT_LOCAL_MODELS.port)
  check('پورت معتبر می‌ماند', normalizeLocalModels({ port: 8123 }).port === 8123)
  check(
    'مدل خالی → پیش‌فرض',
    normalizeLocalModels({ ttsModelId: '   ' }).ttsModelId === DEFAULT_LOCAL_MODELS.ttsModelId,
  )

  console.log('3) رانگ محلی:')
  const cfg = {
    ...DEFAULT_LOCAL_MODELS,
    port: 8123,
    ttsModelId: 'cilla-lite',
    sttModelId: 'whisper-fa-turbo',
  }
  lm.noteLocalServerRunning(false)
  check('سرور خواب → هیچ رانگی', lm.localTtsRung(cfg) === null && lm.localSttRung(cfg) === null)

  lm.noteLocalServerRunning(true)
  const tts = lm.localTtsRung(cfg)
  const stt = lm.localSttRung(cfg)
  check('TTS رانگ از نوع custom', tts?.kind === 'custom', tts)
  check('TTS رانگ همان آدرس یکتا', tts?.baseUrl === 'http://127.0.0.1:8123', tts)
  check('TTS رانگ مدل انتخاب‌شده', tts?.model === 'cilla-lite', tts)
  check('STT رانگ مدل انتخاب‌شده', stt?.model === 'whisper-fa-turbo', stt)
  check(
    'مدل خالی → رانگ نداریم',
    lm.localTtsRung({ ...cfg, ttsModelId: '' }) === null,
  )

  console.log('4) زنجیرهٔ TTS: محلی اول، بعد primary و fallbackها:')
  const providers = [
    { id: 'p1', kind: 'openai', baseUrl: 'https://a.example', apiKeys: ['k1'], name: 'A', model: 'm1' },
    { id: 'p2', kind: 'custom', baseUrl: 'https://b.example', apiKeys: [], name: 'B', model: 'm2' },
  ]
  const chain = buildTtsChain({
    settings: { providers },
    localModels: cfg,
    ttsProviderId: 'p1',
    ttsModel: 'gpt-4o-mini-tts',
    ttsFallbacks: [{ providerId: 'p2', model: 'm2' }],
  })
  check('سه رانگ (محلی + ۲ پروایدر)', chain.length === 3, chain.map((c) => c.baseUrl))
  check('راس زنجیره سرور محلی است', chain[0]?.baseUrl === 'http://127.0.0.1:8123', chain[0])
  check('primary دوم است', chain[1]?.baseUrl === 'https://a.example', chain[1])
  check('fallback سوم است', chain[2]?.baseUrl === 'https://b.example', chain[2])

  lm.noteLocalServerRunning(false)
  const noLocal = buildTtsChain({
    settings: { providers },
    localModels: cfg,
    ttsProviderId: 'p1',
  })
  check('سرور خواب → زنجیره فقط پروایدرها', noLocal.length === 1, noLocal.length)

  if (failed > 0) {
    console.error(`\n${failed} تست شکست خورد`)
    process.exit(1)
  }
  console.log('\nهمهٔ تست‌ها گذشتند ✅')
}

main().catch((err) => {
  console.error(err)
  process.exit(1)
})
