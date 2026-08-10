#include <linux/input.h>
#include <linux/uinput.h>
#include <fcntl.h>
#include <unistd.h>
#include <poll.h>
#include <dirent.h>
#include <errno.h>
#include <sys/ioctl.h>
#include <cstdint>
#include <cstring>
#include <csignal>
#include <iostream>
#include <fstream>
#include <sstream>
#include <vector>
#include <string>
#include <unordered_map>
#include <algorithm>
#include <chrono>
#include <mutex>

// ---------------------------------------------------------------------------
// Config path
// ---------------------------------------------------------------------------

static const char* configPath() {
    const char* env = getenv("SNAPTAP_CONFIG");
    return env ? env : "/etc/snaptap/config.json";
}

// ---------------------------------------------------------------------------
// Key name -> code map
// ---------------------------------------------------------------------------

static const std::unordered_map<std::string, int> KEY_CODES = {
    {"KEY_ESC",        KEY_ESC},
    {"KEY_1",          KEY_1},
    {"KEY_2",          KEY_2},
    {"KEY_3",          KEY_3},
    {"KEY_4",          KEY_4},
    {"KEY_5",          KEY_5},
    {"KEY_6",          KEY_6},
    {"KEY_7",          KEY_7},
    {"KEY_8",          KEY_8},
    {"KEY_9",          KEY_9},
    {"KEY_0",          KEY_0},
    {"KEY_MINUS",      KEY_MINUS},
    {"KEY_EQUAL",      KEY_EQUAL},
    {"KEY_BACKSPACE",  KEY_BACKSPACE},
    {"KEY_TAB",        KEY_TAB},
    {"KEY_Q",          KEY_Q},
    {"KEY_W",          KEY_W},
    {"KEY_E",          KEY_E},
    {"KEY_R",          KEY_R},
    {"KEY_T",          KEY_T},
    {"KEY_Y",          KEY_Y},
    {"KEY_U",          KEY_U},
    {"KEY_I",          KEY_I},
    {"KEY_O",          KEY_O},
    {"KEY_P",          KEY_P},
    {"KEY_LEFTBRACE",  KEY_LEFTBRACE},
    {"KEY_RIGHTBRACE", KEY_RIGHTBRACE},
    {"KEY_ENTER",      KEY_ENTER},
    {"KEY_LEFTCTRL",   KEY_LEFTCTRL},
    {"KEY_A",          KEY_A},
    {"KEY_S",          KEY_S},
    {"KEY_D",          KEY_D},
    {"KEY_F",          KEY_F},
    {"KEY_G",          KEY_G},
    {"KEY_H",          KEY_H},
    {"KEY_J",          KEY_J},
    {"KEY_K",          KEY_K},
    {"KEY_L",          KEY_L},
    {"KEY_SEMICOLON",  KEY_SEMICOLON},
    {"KEY_APOSTROPHE", KEY_APOSTROPHE},
    {"KEY_GRAVE",      KEY_GRAVE},
    {"KEY_LEFTSHIFT",  KEY_LEFTSHIFT},
    {"KEY_BACKSLASH",  KEY_BACKSLASH},
    {"KEY_Z",          KEY_Z},
    {"KEY_X",          KEY_X},
    {"KEY_C",          KEY_C},
    {"KEY_V",          KEY_V},
    {"KEY_B",          KEY_B},
    {"KEY_N",          KEY_N},
    {"KEY_M",          KEY_M},
    {"KEY_COMMA",      KEY_COMMA},
    {"KEY_DOT",        KEY_DOT},
    {"KEY_SLASH",      KEY_SLASH},
    {"KEY_RIGHTSHIFT", KEY_RIGHTSHIFT},
    {"KEY_LEFTALT",    KEY_LEFTALT},
    {"KEY_SPACE",      KEY_SPACE},
    {"KEY_CAPSLOCK",   KEY_CAPSLOCK},
    {"KEY_F1",         KEY_F1},
    {"KEY_F2",         KEY_F2},
    {"KEY_F3",         KEY_F3},
    {"KEY_F4",         KEY_F4},
    {"KEY_F5",         KEY_F5},
    {"KEY_F6",         KEY_F6},
    {"KEY_F7",         KEY_F7},
    {"KEY_F8",         KEY_F8},
    {"KEY_F9",         KEY_F9},
    {"KEY_F10",        KEY_F10},
    {"KEY_NUMLOCK",    KEY_NUMLOCK},
    {"KEY_SCROLLLOCK", KEY_SCROLLLOCK},
    {"KEY_KP7",        KEY_KP7},
    {"KEY_KP8",        KEY_KP8},
    {"KEY_KP9",        KEY_KP9},
    {"KEY_KPMINUS",    KEY_KPMINUS},
    {"KEY_KP4",        KEY_KP4},
    {"KEY_KP5",        KEY_KP5},
    {"KEY_KP6",        KEY_KP6},
    {"KEY_KPPLUS",     KEY_KPPLUS},
    {"KEY_KP1",        KEY_KP1},
    {"KEY_KP2",        KEY_KP2},
    {"KEY_KP3",        KEY_KP3},
    {"KEY_KP0",        KEY_KP0},
    {"KEY_KPDOT",      KEY_KPDOT},
    {"KEY_F11",        KEY_F11},
    {"KEY_F12",        KEY_F12},
    {"KEY_KPENTER",    KEY_KPENTER},
    {"KEY_RIGHTCTRL",  KEY_RIGHTCTRL},
    {"KEY_KPSLASH",    KEY_KPSLASH},
    {"KEY_SYSRQ",      KEY_SYSRQ},
    {"KEY_RIGHTALT",   KEY_RIGHTALT},
    {"KEY_HOME",       KEY_HOME},
    {"KEY_UP",         KEY_UP},
    {"KEY_PAGEUP",     KEY_PAGEUP},
    {"KEY_LEFT",       KEY_LEFT},
    {"KEY_RIGHT",      KEY_RIGHT},
    {"KEY_END",        KEY_END},
    {"KEY_DOWN",       KEY_DOWN},
    {"KEY_PAGEDOWN",   KEY_PAGEDOWN},
    {"KEY_INSERT",     KEY_INSERT},
    {"KEY_DELETE",     KEY_DELETE},
    {"KEY_LEFTMETA",   KEY_LEFTMETA},
    {"KEY_RIGHTMETA",  KEY_RIGHTMETA},
    {"KEY_COMPOSE",    KEY_COMPOSE},
    {"KEY_KPASTERISK", KEY_KPASTERISK},
};

// ---------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------

struct Pair {
    int  a, b;
    bool aDown = false;
    bool bDown = false;
};

static std::vector<Pair>   pairs;
static std::mutex          pairsMtx;
static volatile sig_atomic_t reloadFlag = 0;

// minimal JSON string extractor: finds value of given key in a JSON object string
static std::string jsonStr(const std::string& obj, const std::string& key) {
    std::string needle = "\"" + key + "\"";
    auto pos = obj.find(needle);
    if (pos == std::string::npos) return "";
    pos = obj.find('"', pos + needle.size() + 1); // opening quote of value
    if (pos == std::string::npos) return "";
    auto end = obj.find('"', pos + 1);
    if (end == std::string::npos) return "";
    return obj.substr(pos + 1, end - pos - 1);
}

static std::vector<Pair> parseConfig(const std::string& path) {
    std::ifstream f(path);
    if (!f) {
        std::cerr << "Config not found: " << path << " - using defaults\n";
        return {
            { KEY_A,    KEY_D     },
            { KEY_W,    KEY_S     },
            { KEY_LEFT, KEY_RIGHT },
            { KEY_UP,   KEY_DOWN  },
        };
    }

    std::ostringstream ss;
    ss << f.rdbuf();
    const std::string json = ss.str();

    std::vector<Pair> result;

    // iterate over array objects { ... }
    size_t pos = 0;
    while (pos < json.size()) {
        auto open = json.find('{', pos);
        if (open == std::string::npos) break;
        // skip the outer object
        if (pos == 0) { pos = open + 1; continue; }

        auto close = json.find('}', open + 1);
        if (close == std::string::npos) break;

        std::string obj = json.substr(open, close - open + 1);

        std::string aName = jsonStr(obj, "a");
        std::string bName = jsonStr(obj, "b");

        auto itA = KEY_CODES.find(aName);
        auto itB = KEY_CODES.find(bName);

        if (itA != KEY_CODES.end() && itB != KEY_CODES.end()) {
            result.push_back({ itA->second, itB->second });
        } else {
            if (!aName.empty() && itA == KEY_CODES.end())
                std::cerr << "Unknown key: " << aName << "\n";
            if (!bName.empty() && itB == KEY_CODES.end())
                std::cerr << "Unknown key: " << bName << "\n";
        }

        pos = close + 1;
    }

    if (result.empty()) {
        std::cerr << "Config has no valid pairs - using defaults\n";
        return {
            { KEY_A,    KEY_D     },
            { KEY_W,    KEY_S     },
            { KEY_LEFT, KEY_RIGHT },
            { KEY_UP,   KEY_DOWN  },
        };
    }

    return result;
}

static void loadConfig() {
    auto loaded = parseConfig(configPath());
    std::lock_guard<std::mutex> lk(pairsMtx);
    // preserve down-state for pairs that survive the reload
    for (auto& next : loaded) {
        for (const auto& cur : pairs) {
            if (cur.a == next.a && cur.b == next.b) {
                next.aDown = cur.aDown;
                next.bDown = cur.bDown;
                break;
            }
        }
    }
    pairs = std::move(loaded);
    std::cout << "Config loaded: " << pairs.size() << " pair(s)\n";
    for (const auto& p : pairs)
        std::cout << "  " << p.a << " <-> " << p.b << "\n";
}

// ---------------------------------------------------------------------------
// Signal handlers
// ---------------------------------------------------------------------------

static volatile sig_atomic_t running = 1;
static volatile sig_atomic_t outputFailed = 0;
static void onSignal(int)  { running = false; }
static void onReload(int)  { reloadFlag = 1;  }

// ---------------------------------------------------------------------------
// Device
// ---------------------------------------------------------------------------

static bool testBit(const uint8_t* bits, int n) {
    return (bits[n / 8] >> (n % 8)) & 1;
}

static bool isKeyboard(int fd) {
    uint8_t ev[EV_MAX / 8 + 1]   = {};
    uint8_t key[KEY_MAX / 8 + 1] = {};
    if (ioctl(fd, EVIOCGBIT(0, sizeof(ev)),        ev)  < 0) return false;
    if (!testBit(ev, EV_KEY))                               return false;
    if (ioctl(fd, EVIOCGBIT(EV_KEY, sizeof(key)), key) < 0) return false;
    return testBit(key, KEY_A)    && testBit(key, KEY_D) &&
           testBit(key, KEY_LEFT) && testBit(key, KEY_RIGHT);
}

struct Device {
    int         fd;
    std::string path;
    std::string name;
};

static Device openDevice(const std::string& path) {
    int fd = open(path.c_str(), O_RDONLY | O_NONBLOCK);
    if (fd < 0) return { -1, path, "" };
    if (!isKeyboard(fd)) { close(fd); return { -1, path, "" }; }
    char name[256] = {};
    ioctl(fd, EVIOCGNAME(sizeof(name)), name);
    // A runtime rescan can see our own uinput device. Grabbing it would feed
    // generated events back into SnapTap and make input appear to hang.
    if (strcmp(name, "SnapTap Virtual Keyboard") == 0) {
        close(fd);
        return { -1, path, "" };
    }
    if (ioctl(fd, EVIOCGRAB, 1) < 0) {
        std::cerr << "Cannot grab " << path << " - run with sudo\n";
        close(fd);
        return { -1, path, "" };
    }
    return { fd, path, std::string(name) };
}

static void closeDevice(Device& dev) {
    if (dev.fd < 0) return;
    ioctl(dev.fd, EVIOCGRAB, 0);
    close(dev.fd);
    dev.fd = -1;
}

static std::vector<Device> openKeyboards() {
    std::vector<Device> devs;
    DIR* dir = opendir("/dev/input");
    if (!dir) { std::cerr << "Cannot open /dev/input\n"; return devs; }
    struct dirent* ent;
    while ((ent = readdir(dir))) {
        if (strncmp(ent->d_name, "event", 5) != 0) continue;
        auto dev = openDevice("/dev/input/" + std::string(ent->d_name));
        if (dev.fd < 0) continue;
        std::cout << "Grabbed: " << dev.path << " (" << dev.name << ")\n";
        devs.push_back(dev);
    }
    closedir(dir);
    return devs;
}

// ---------------------------------------------------------------------------
// Virtual device
// ---------------------------------------------------------------------------

static int createVirtual() {
    int ufd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);
    if (ufd < 0) {
        std::cerr << "Cannot open /dev/uinput\n";
        return -1;
    }
    ioctl(ufd, UI_SET_EVBIT, EV_KEY);
    ioctl(ufd, UI_SET_EVBIT, EV_SYN);
    ioctl(ufd, UI_SET_EVBIT, EV_REP);
    for (int i = 0; i < KEY_MAX; i++) ioctl(ufd, UI_SET_KEYBIT, i);

    struct uinput_setup us = {};
    us.id.bustype = BUS_USB;
    us.id.vendor  = 0x1234;
    us.id.product = 0x5678;
    strcpy(us.name, "SnapTap Virtual Keyboard");

    if (ioctl(ufd, UI_DEV_SETUP, &us) < 0 || ioctl(ufd, UI_DEV_CREATE) < 0) {
        std::cerr << "Cannot create virtual device\n";
        close(ufd);
        return -1;
    }
    return ufd;
}

static bool emit(int ufd, uint16_t type, uint16_t code, int32_t val) {
    struct input_event ev = {};
    ev.type = type; ev.code = code; ev.value = val;
    while (true) {
        ssize_t n = write(ufd, &ev, sizeof(ev));
        if (n == (ssize_t)sizeof(ev)) return true;
        if (n < 0 && errno == EINTR) continue;
        if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) {
            pollfd pfd = { ufd, POLLOUT, 0 };
            if (poll(&pfd, 1, 100) > 0) continue;
        }
        std::cerr << "uinput write error: "
                  << (n < 0 ? strerror(errno) : "short write") << "\n";
        outputFailed = 1;
        return false;
    }
}

static void emitKey(int ufd, int code, int val) {
    emit(ufd, EV_KEY, static_cast<uint16_t>(code), val);
    emit(ufd, EV_SYN, SYN_REPORT, 0);
}

static void releaseHeldKeys(int ufd, int devfd) {
    uint8_t keystate[KEY_MAX / 8 + 1] = {};
    if (ioctl(devfd, EVIOCGKEY(sizeof(keystate)), keystate) < 0) return;
    bool any = false;
    for (int code = 0; code < KEY_MAX; code++) {
        if (!testBit(keystate, code)) continue;
        emit(ufd, EV_KEY, static_cast<uint16_t>(code), 0);
        any = true;
    }
    if (any) emit(ufd, EV_SYN, SYN_REPORT, 0);
}

// ---------------------------------------------------------------------------
// Snap tap
// ---------------------------------------------------------------------------

static void resetPairs() {
    std::lock_guard<std::mutex> lk(pairsMtx);
    for (auto& p : pairs) p.aDown = p.bDown = false;
}

// val: 0=up 1=down 2=repeat
static void handleKey(int ufd, int code, int val) {
    std::lock_guard<std::mutex> lk(pairsMtx);

    Pair* pair   = nullptr;
    bool  isKeyA = false;
    for (auto& p : pairs) {
        if (p.a == code) { pair = &p; isKeyA = true;  break; }
        if (p.b == code) { pair = &p; isKeyA = false; break; }
    }

    if (!pair) {
        emit(ufd, EV_KEY, static_cast<uint16_t>(code), val);
        emit(ufd, EV_SYN, SYN_REPORT, 0);
        return;
    }

    bool& selfDown  = isKeyA ? pair->aDown : pair->bDown;
    bool& otherDown = isKeyA ? pair->bDown : pair->aDown;
    int   otherCode = isKeyA ? pair->b     : pair->a;

    if (val == 1) {
        if (selfDown) { if (!otherDown) emitKey(ufd, code, 2); return; }
        selfDown = true;
        if (otherDown) emitKey(ufd, otherCode, 0);
        emitKey(ufd, code, 1);
    } else if (val == 0) {
        selfDown = false;
        emitKey(ufd, code, 0);
        if (otherDown) emitKey(ufd, otherCode, 1);
    } else {
        if (!otherDown) emitKey(ufd, code, 2);
    }
}

// ---------------------------------------------------------------------------
// Device recovery
// ---------------------------------------------------------------------------

static bool tryReopen(Device& dev, int ufd) {
    closeDevice(dev);
    auto fresh = openDevice(dev.path);
    if (fresh.fd < 0) return false;
    dev.fd = fresh.fd;
    std::cout << "Reopened: " << dev.path << "\n";
    resetPairs();
    releaseHeldKeys(ufd, dev.fd);
    return true;
}

static void refreshKeyboards(std::vector<Device>& devs, int ufd) {
    // Retry known paths first.
    for (auto& dev : devs) {
        if (dev.fd < 0) tryReopen(dev, ufd);
    }

    // A reconnected device is free to receive a different eventN path, so a
    // fixed startup list is not sufficient.
    DIR* dir = opendir("/dev/input");
    if (!dir) return;
    struct dirent* ent;
    while ((ent = readdir(dir))) {
        if (strncmp(ent->d_name, "event", 5) != 0) continue;
        std::string path = "/dev/input/" + std::string(ent->d_name);
        auto known = std::find_if(devs.begin(), devs.end(), [&](const Device& d) {
            return d.path == path;
        });
        if (known != devs.end()) continue;
        auto dev = openDevice(path);
        if (dev.fd < 0) continue;
        std::cout << "Grabbed new device: " << dev.path << " (" << dev.name << ")\n";
        releaseHeldKeys(ufd, dev.fd);
        devs.push_back(std::move(dev));
        resetPairs();
    }
    closedir(dir);
}

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

int main() {
    signal(SIGINT,  onSignal);
    signal(SIGTERM, onSignal);
    signal(SIGUSR1, onReload);

    loadConfig();

    auto devs = openKeyboards();
    if (devs.empty()) {
        std::cerr << "No keyboards found or none could be grabbed.\n";
        return 1;
    }

    int ufd = createVirtual();
    if (ufd < 0) {
        for (auto& d : devs) closeDevice(d);
        return 1;
    }

    usleep(100000);
    for (auto& d : devs) releaseHeldKeys(ufd, d.fd);

    std::cout << "Snap Tap active. SIGUSR1 to reload config. Ctrl+C to stop.\n";

    int exitCode = 0;
    auto nextRefresh = std::chrono::steady_clock::now();
    while (running && !outputFailed) {
        // hot reload
        if (reloadFlag) {
            reloadFlag = 0;
            loadConfig();
        }

        auto now = std::chrono::steady_clock::now();
        if (now >= nextRefresh) {
            refreshKeyboards(devs, ufd);
            nextRefresh = now + std::chrono::seconds(1);
        }

        std::vector<pollfd>  pfds;
        std::vector<Device*> pdevs;
        for (auto& d : devs) {
            if (d.fd < 0) continue;
            pfds.push_back({ d.fd, POLLIN, 0 });
            pdevs.push_back(&d);
        }

        int ret = poll(pfds.data(), pfds.size(), 1000);
        if (ret < 0) {
            if (errno == EINTR) continue;
            std::cerr << "poll error: " << strerror(errno) << "\n";
            exitCode = 1;
            break;
        }
        if (ret == 0) continue;

        for (size_t i = 0; i < pfds.size(); i++) {
            short rev = pfds[i].revents;
            if (rev & (POLLERR | POLLHUP | POLLNVAL)) {
                std::cerr << "Device error on " << pdevs[i]->path << "\n";
                closeDevice(*pdevs[i]);
                tryReopen(*pdevs[i], ufd);
                continue;
            }
            if (!(rev & POLLIN)) continue;

            struct input_event ev;
            while (true) {
                ssize_t n = read(pfds[i].fd, &ev, sizeof(ev));
                if (n == (ssize_t)sizeof(ev)) {
                    if      (ev.type == EV_KEY) handleKey(ufd, ev.code, ev.value);
                    else if (ev.type == EV_SYN) {}
                    else    emit(ufd, ev.type, ev.code, ev.value);
                } else {
                    if (n < 0 && errno != EAGAIN && errno != EWOULDBLOCK) {
                        std::cerr << "Read error on " << pdevs[i]->path
                                  << ": " << strerror(errno) << "\n";
                        closeDevice(*pdevs[i]);
                        tryReopen(*pdevs[i], ufd);
                    }
                    break;
                }
            }
        }
    }

    if (outputFailed) exitCode = 1;

    std::cout << "\nShutting down.\n";
    for (auto& d : devs) closeDevice(d);
    ioctl(ufd, UI_DEV_DESTROY);
    close(ufd);
    return exitCode;
}
