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
#include <vector>
#include <string>
#include <algorithm>

static volatile bool running = true;
static void onSignal(int) { running = false; }

// --- device detection ---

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
    if (ioctl(fd, EVIOCGRAB, 1) < 0) {
        std::cerr << "Cannot grab " << path << " - run with sudo\n";
        close(fd);
        return { -1, path, "" };
    }
    char name[256] = {};
    ioctl(fd, EVIOCGNAME(sizeof(name)), name);
    return { fd, path, std::string(name) };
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

// --- virtual device ---

static int createVirtual() {
    int ufd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);
    if (ufd < 0) {
        std::cerr << "Cannot open /dev/uinput. Try: sudo modprobe uinput\n";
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

static void emit(int ufd, uint16_t type, uint16_t code, int32_t val) {
    struct input_event ev = {};
    ev.type  = type;
    ev.code  = code;
    ev.value = val;
    write(ufd, &ev, sizeof(ev));
}

static void emitKey(int ufd, int code, int val) {
    emit(ufd, EV_KEY, code, val);
    emit(ufd, EV_SYN, SYN_REPORT, 0);
}

// --- snap tap ---

struct Pair {
    int  a, b;
    bool aDown = false;
    bool bDown = false;
};

static std::vector<Pair> pairs = {
    { KEY_A,    KEY_D     },
    { KEY_W,    KEY_S     },
    { KEY_LEFT, KEY_RIGHT },
    { KEY_UP,   KEY_DOWN  },
};

static void resetPairs() {
    for (auto& p : pairs) p.aDown = p.bDown = false;
}

// val: 0=up 1=down 2=repeat
static void handleKey(int ufd, int code, int val) {
    Pair* pair   = nullptr;
    bool  isKeyA = false;

    for (auto& p : pairs) {
        if (p.a == code) { pair = &p; isKeyA = true;  break; }
        if (p.b == code) { pair = &p; isKeyA = false; break; }
    }

    if (!pair) {
        emit(ufd, EV_KEY, code, val);
        emit(ufd, EV_SYN, SYN_REPORT, 0);
        return;
    }

    bool& selfDown  = isKeyA ? pair->aDown : pair->bDown;
    bool& otherDown = isKeyA ? pair->bDown : pair->aDown;
    int   otherCode = isKeyA ? pair->b     : pair->a;

    if (val == 1) {
        if (selfDown) {
            if (!otherDown) emitKey(ufd, code, 2);
            return;
        }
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

// --- device recovery ---

static void closeDevice(Device& dev) {
    if (dev.fd < 0) return;
    ioctl(dev.fd, EVIOCGRAB, 0);
    close(dev.fd);
    dev.fd = -1;
}

static bool tryReopen(Device& dev) {
    closeDevice(dev);
    auto fresh = openDevice(dev.path);
    if (fresh.fd < 0) return false;
    dev.fd = fresh.fd;
    std::cout << "Reopened: " << dev.path << "\n";
    resetPairs();
    return true;
}

int main() {
    signal(SIGINT,  onSignal);
    signal(SIGTERM, onSignal);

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
    std::cout << "Snap Tap active. Ctrl+C to stop.\n";

    while (running) {
        // rebuild pollfd list from live devices
        std::vector<pollfd>  pfds;
        std::vector<Device*> pdevs;
        for (auto& d : devs) {
            if (d.fd < 0) continue;
            pfds.push_back({ d.fd, POLLIN, 0 });
            pdevs.push_back(&d);
        }

        if (pfds.empty()) {
            // all devices lost - wait and retry
            sleep(1);
            for (auto& d : devs) tryReopen(d);
            continue;
        }

        int ret = poll(pfds.data(), pfds.size(), 1000);

        if (ret < 0) {
            if (errno == EINTR) continue; // signal interrupted poll - normal
            std::cerr << "poll error: " << strerror(errno) << "\n";
            break;
        }

        if (ret == 0) continue; // timeout - no events, loop again

        for (size_t i = 0; i < pfds.size(); i++) {
            short rev = pfds[i].revents;

            // device error or hangup - close and reopen on next iteration
            if (rev & (POLLERR | POLLHUP)) {
                std::cerr << "Device error on " << pdevs[i]->path
                          << " - will reopen\n";
                closeDevice(*pdevs[i]);
                tryReopen(*pdevs[i]);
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
                        // real read error - device probably gone
                        std::cerr << "Read error on " << pdevs[i]->path
                                  << ": " << strerror(errno) << " - will reopen\n";
                        closeDevice(*pdevs[i]);
                        tryReopen(*pdevs[i]);
                    }
                    break;
                }
            }
        }
    }

    std::cout << "\nShutting down.\n";
    for (auto& d : devs) closeDevice(d);
    ioctl(ufd, UI_DEV_DESTROY);
    close(ufd);
    return 0;
}
