"""Stand-in for pynput.keyboard: Key enum (with Xorg-style left aliases), KeyCode, Listener."""
import enum


class Key(enum.Enum):
    shift = 'shift'
    shift_l = 'shift'      # alias, as on Xorg
    shift_r = 'shift_r'
    ctrl = 'ctrl'
    ctrl_l = 'ctrl'
    ctrl_r = 'ctrl_r'
    alt = 'alt'
    alt_l = 'alt'
    alt_r = 'alt_r'
    alt_gr = 'alt_gr'
    cmd = 'cmd'
    cmd_l = 'cmd'
    cmd_r = 'cmd_r'
    space = 'space'
    esc = 'esc'
    backspace = 'backspace'
    enter = 'enter'


class KeyCode:
    def __init__(self, char, code=None):
        self.char = char
        if code is not None:
            self._vm_code = code          # what vim_mouse's X11 listener attaches

    def __eq__(self, other):
        return isinstance(other, KeyCode) and other.char == self.char

    def __hash__(self):
        return hash(self.char)


listeners = []


class Listener:
    def __init__(self, on_press, on_release, suppress=False):
        self.on_press, self.on_release, self._suppress = on_press, on_release, suppress
        self.running = False
        listeners.append(self)

    @property
    def suppress(self):
        return self._suppress

    def start(self):
        self.running = True

    def stop(self):
        self.running = False
