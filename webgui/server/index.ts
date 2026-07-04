import { Hono } from 'hono'
import { serveStatic } from 'hono/bun'
import { listDevices } from './services/keyboard'
import { readConfig, writeConfig } from './services/config'
import { getStatus, start, stop, reload } from './services/snaptap'

const app = new Hono()
const PORT = Number(process.env.PORT ?? 3001)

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
  const body = await c.req.json()
  await writeConfig(body)
  await reload()
  return c.json({ ok: true })
})

// --- static (prod) ---
// in dev, vite proxies /api to this server and serves its own static files
app.use('/*', serveStatic({ root: './dist' }))

// --- websocket for key picker ---
// upgrade /ws to WebSocket, stream raw key events from grabbed device
// TODO: implement in services/keyboard.ts

// --- start ---

const server = Bun.serve({
  port: PORT,
  fetch: app.fetch,
  // websocket handler goes here once implemented
})

console.log(`snaptap webgui running on http://localhost:${server.port}`)
