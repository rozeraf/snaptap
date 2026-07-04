// shared between server and client

export interface KeyInfo {
  code: number   // linux key code (e.g. 30 = KEY_A)
  name: string   // "KEY_A"
  label: string  // "A" - human readable
}

export interface Device {
  id: string      // "event3"
  name: string    // "Logitech USB Keyboard"
  path: string    // "/dev/input/event3"
  keys: KeyInfo[]
}

export interface Pair {
  a: string       // key name e.g. "KEY_A"
  b: string       // key name e.g. "KEY_D"
  label?: string  // optional user label e.g. "Strafe"
}

export interface Config {
  pairs: Pair[]
}

export interface Status {
  running: boolean
  pid?: number
}

// websocket message sent from server when a key event occurs (for key picker)
export interface KeyEvent {
  type: 'down' | 'up'
  key: KeyInfo
}
