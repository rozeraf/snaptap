import type { Status } from '../types'

interface Props {
  status: Status | null
  busy: boolean
  onStart: () => void
  onStop:  () => void
}

export default function StatusBar({ status, busy, onStart, onStop }: Props) {
  const running = status?.running ?? false

  return (
    <div className="status-bar">
      <span className={`indicator ${running ? 'on' : 'off'}`} />
      <span>{running ? `running (pid ${status?.pid})` : 'stopped'}</span>
      {running
        ? <button disabled={busy} onClick={onStop}>{busy ? 'working…' : 'stop'}</button>
        : <button disabled={busy} onClick={onStart}>{busy ? 'working…' : 'start'}</button>
      }
    </div>
  )
}
