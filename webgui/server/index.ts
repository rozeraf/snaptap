import { Hono } from 'hono'
import { serveStatic } from 'hono/bun'
import type { Config } from '../src/types'
import { listDevices } from './services/keyboard'
import { readConfig, validateConfig, writeConfig } from './services/config'
import { getStatus, start, stop, reload } from './services/snaptap'

const app = new Hono()
const PORT = Number(process.env.PORT ?? 3001)
const HOST = process.env.HOST ?? '127.0.0.1'
const MAX_CONFIG_BYTES = 64 * 1024

app.use('/api/*', async (c, next) => {
  if (c.req.method !== 'GET') {
    const origin = c.req.header('Origin')
    const host = c.req.header('Host')
    if (origin && origin !== `http://${host}`) {
      return c.json({ error: 'cross-origin request rejected' }, 403)
    }
  }
  await next()
})

// --- api ---

app.get('/api/status', async (c) => {
  return c.json(await getStatus())
})

app.post('/api/start', async (c) => {
  await start()
  return c.json({ ok: true })
})

app.post('/api/stop', async (c) => {
  await stop()
  return c.json({ ok: true })
})

app.get('/api/devices', async (c) => {
  return c.json(await listDevices())
})

app.get('/api/config', async (c) => {
  return c.json(await readConfig())
})

app.put('/api/config', async (c) => {
  const raw = await c.req.text()
  if (raw.length > MAX_CONFIG_BYTES) {
    return c.json({ error: 'config is too large' }, 413)
  }
  let body: Config
  try {
    body = validateConfig(JSON.parse(raw))
  } catch (error) {
    const message = error instanceof Error ? error.message : 'invalid config'
    return c.json({ error: message }, 400)
  }
  await writeConfig(body)
  await reload()
  return c.json({ ok: true })
})

// --- static (prod) ---
// in dev, vite proxies /api to this server and serves its own static files
app.use('/*', serveStatic({ root: new URL('../dist', import.meta.url).pathname }))

app.onError((error, c) => {
  console.error(error)
  return c.json({ error: error.message || 'internal server error' }, 500)
})

// --- start ---

const server = Bun.serve({
  hostname: HOST,
  port: PORT,
  fetch: app.fetch,
})

console.log(`snaptap webgui running on http://${HOST}:${server.port}`)
