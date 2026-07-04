import type { Status } from '../types'

interface Props {
  status: Status | null
  onStart: () => void
  onStop:  () => void
}

export default function StatusBar({ status, onStart, onStop }: Props) {
  const running = status?.running ?? false

  return (
    <div className="status-bar">
      <span className={`indicator ${running ? 'on' : 'off'}`} />
      <span>{running ? `running (pid ${status?.pid})` : 'stopped'}</span>
      {running
        ? <button onClick={onStop}>stop</button>
        : <button onClick={onStart}>start</button>
      }
    </div>
  )
}
