import type { Device, KeyInfo } from '../../src/types'

// linux key code -> name + label
// subset of /usr/include/linux/input-event-codes.h
const KEY_MAP: Record<number, [string, string]> = {
  1:   ['KEY_ESC',        'Esc'],
  2:   ['KEY_1',          '1'],
  3:   ['KEY_2',          '2'],
  4:   ['KEY_3',          '3'],
  5:   ['KEY_4',          '4'],
  6:   ['KEY_5',          '5'],
  7:   ['KEY_6',          '6'],
  8:   ['KEY_7',          '7'],
  9:   ['KEY_8',          '8'],
  10:  ['KEY_9',          '9'],
  11:  ['KEY_0',          '0'],
  12:  ['KEY_MINUS',      '-'],
  13:  ['KEY_EQUAL',      '='],
  14:  ['KEY_BACKSPACE',  'Backspace'],
  15:  ['KEY_TAB',        'Tab'],
  16:  ['KEY_Q',          'Q'],
  17:  ['KEY_W',          'W'],
  18:  ['KEY_E',          'E'],
  19:  ['KEY_R',          'R'],
  20:  ['KEY_T',          'T'],
  21:  ['KEY_Y',          'Y'],
  22:  ['KEY_U',          'U'],
  23:  ['KEY_I',          'I'],
  24:  ['KEY_O',          'O'],
  25:  ['KEY_P',          'P'],
  26:  ['KEY_LEFTBRACE',  '['],
  27:  ['KEY_RIGHTBRACE', ']'],
  28:  ['KEY_ENTER',      'Enter'],
  29:  ['KEY_LEFTCTRL',   'L.Ctrl'],
  30:  ['KEY_A',          'A'],
  31:  ['KEY_S',          'S'],
  32:  ['KEY_D',          'D'],
  33:  ['KEY_F',          'F'],
  34:  ['KEY_G',          'G'],
  35:  ['KEY_H',          'H'],
  36:  ['KEY_J',          'J'],
  37:  ['KEY_K',          'K'],
  38:  ['KEY_L',          'L'],
  39:  ['KEY_SEMICOLON',  ';'],
  40:  ['KEY_APOSTROPHE', "'"],
  41:  ['KEY_GRAVE',      '`'],
  42:  ['KEY_LEFTSHIFT',  'L.Shift'],
  43:  ['KEY_BACKSLASH',  '\\'],
  44:  ['KEY_Z',          'Z'],
  45:  ['KEY_X',          'X'],
  46:  ['KEY_C',          'C'],
  47:  ['KEY_V',          'V'],
  48:  ['KEY_B',          'B'],
  49:  ['KEY_N',          'N'],
  50:  ['KEY_M',          'M'],
  51:  ['KEY_COMMA',      ','],
  52:  ['KEY_DOT',        '.'],
  53:  ['KEY_SLASH',      '/'],
  54:  ['KEY_RIGHTSHIFT', 'R.Shift'],
  55:  ['KEY_KPASTERISK', 'Num *'],
  56:  ['KEY_LEFTALT',    'L.Alt'],
  57:  ['KEY_SPACE',      'Space'],
  58:  ['KEY_CAPSLOCK',   'Caps Lock'],
  59:  ['KEY_F1',         'F1'],
  60:  ['KEY_F2',         'F2'],
  61:  ['KEY_F3',         'F3'],
  62:  ['KEY_F4',         'F4'],
  63:  ['KEY_F5',         'F5'],
  64:  ['KEY_F6',         'F6'],
  65:  ['KEY_F7',         'F7'],
  66:  ['KEY_F8',         'F8'],
  67:  ['KEY_F9',         'F9'],
  68:  ['KEY_F10',        'F10'],
  69:  ['KEY_NUMLOCK',    'Num Lock'],
  70:  ['KEY_SCROLLLOCK', 'Scroll Lock'],
  71:  ['KEY_KP7',        'Num 7'],
  72:  ['KEY_KP8',        'Num 8'],
  73:  ['KEY_KP9',        'Num 9'],
  74:  ['KEY_KPMINUS',    'Num -'],
  75:  ['KEY_KP4',        'Num 4'],
  76:  ['KEY_KP5',        'Num 5'],
  77:  ['KEY_KP6',        'Num 6'],
  78:  ['KEY_KPPLUS',     'Num +'],
  79:  ['KEY_KP1',        'Num 1'],
  80:  ['KEY_KP2',        'Num 2'],
  81:  ['KEY_KP3',        'Num 3'],
  82:  ['KEY_KP0',        'Num 0'],
  83:  ['KEY_KPDOT',      'Num .'],
  87:  ['KEY_F11',        'F11'],
  88:  ['KEY_F12',        'F12'],
  96:  ['KEY_KPENTER',    'Num Enter'],
  97:  ['KEY_RIGHTCTRL',  'R.Ctrl'],
  98:  ['KEY_KPSLASH',    'Num /'],
  99:  ['KEY_SYSRQ',      'Print Screen'],
  100: ['KEY_RIGHTALT',   'R.Alt'],
  102: ['KEY_HOME',       'Home'],
  103: ['KEY_UP',         'Up'],
  104: ['KEY_PAGEUP',     'Page Up'],
  105: ['KEY_LEFT',       'Left'],
  106: ['KEY_RIGHT',      'Right'],
  107: ['KEY_END',        'End'],
  108: ['KEY_DOWN',       'Down'],
  109: ['KEY_PAGEDOWN',   'Page Down'],
  110: ['KEY_INSERT',     'Insert'],
  111: ['KEY_DELETE',     'Delete'],
  125: ['KEY_LEFTMETA',   'L.Super'],
  126: ['KEY_RIGHTMETA',  'R.Super'],
  127: ['KEY_COMPOSE',    'Menu'],
}

// decode the hex bitmask from /sys/class/input/eventX/device/capabilities/key
// the file is a space-separated list of 64-bit hex words, LSB-first
function decodeBitmask(raw: string): number[] {
  const words = raw.trim().split(' ').reverse()
  const codes: number[] = []
  let base = 0
  for (const word of words) {
    const val = BigInt('0x' + word)
    for (let bit = 0; bit < 64; bit++) {
      if ((val >> BigInt(bit)) & 1n) codes.push(base + bit)
    }
    base += 64
  }
  return codes
}

function codesToKeys(codes: number[]): KeyInfo[] {
  return codes
    .filter((c) => KEY_MAP[c])
    .map((c) => ({ code: c, name: KEY_MAP[c][0], label: KEY_MAP[c][1] }))
}

// parse /proc/bus/input/devices to find event device ids
async function parseInputDevices(): Promise<{ id: string; name: string }[]> {
  const text = await Bun.file('/proc/bus/input/devices').text()
  const devices: { id: string; name: string }[] = []

  let currentName = ''
  for (const line of text.split('\n')) {
    if (line.startsWith('N: Name=')) {
      currentName = line.slice('N: Name='.length).replace(/"/g, '')
    }
    if (line.startsWith('H: Handlers=')) {
      const match = line.match(/event(\d+)/)
      if (match) devices.push({ id: `event${match[1]}`, name: currentName })
    }
  }
  return devices
}

export async function listDevices(): Promise<Device[]> {
  const raw = await parseInputDevices()
  const devices: Device[] = []

  for (const { id, name } of raw) {
    const capPath = `/sys/class/input/${id}/device/capabilities/key`
    try {
      const bitmask = await Bun.file(capPath).text()
      const codes = decodeBitmask(bitmask)
      const keys = codesToKeys(codes)

      // skip devices with no relevant keys
      if (keys.length < 5) continue

      devices.push({ id, name, path: `/dev/input/${id}`, keys })
    } catch {
      // device has no key capabilities file - skip
    }
  }

  return devices
}

export { KEY_MAP }
