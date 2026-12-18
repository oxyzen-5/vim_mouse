"""
Behaviour tests for vim_mouse.py. Keyboard and mouse libraries are replaced by
stubs and Qt runs offscreen, so these run anywhere:

    python3 tests/test_vim_mouse.py
"""
import os
import sys
import threading
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "stubs"))
sys.path.insert(1, str(HERE.parent))
os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
os.environ["VIM_MOUSE_CONFIG"] = str(HERE / "no-such-config.yaml")

from PyQt5.QtGui import QColor                      # noqa: E402
from PyQt5.QtTest import QTest                      # noqa: E402
from PyQt5.QtWidgets import QApplication            # noqa: E402
from pynput import keyboard as K                    # noqa: E402  (stub)

import vim_mouse as vm                              # noqa: E402

APP = QApplication.instance() or QApplication([])


class FakeMouse:
    def __init__(self):
        self.pos = (10, 10)
        self.calls = []

    def position(self):
        return self.pos

    def move_to(self, x, y):
        self.pos = (x, y)
        self.calls.append(("move_to", x, y))

    def move_by(self, dx, dy):
        self.pos = (self.pos[0] + dx, self.pos[1] + dy)
        self.calls.append(("move_by", dx, dy))

    def click(self, button="left"):
        self.calls.append(("click", button))

    def down(self, button="left"):
        self.calls.append(("down", button))

    def up(self, button="left"):
        self.calls.append(("up", button))

    def scroll(self, n):
        self.calls.append(("scroll", n))

    def hscroll(self, n):
        self.calls.append(("hscroll", n))

    def names(self):
        return [c[0] for c in self.calls]


class FakeNotifier:
    def __init__(self):
        self.toasts, self.badge_text = [], None

    def toast(self, text, kind="info", ms=1500):
        self.toasts.append(text)

    def badge(self, text=None, kind="free"):
        self.badge_text = text


class FakeGrab:
    def __init__(self):
        self.active = False
        self.fail = False

    def set(self, on):
        if on and self.fail:
            return False
        self.active = on
        return True

    def drain(self):
        pass


def key(name):
    return getattr(K.Key, name) if len(name) > 1 else K.KeyCode(name)


class FakeFx:
    """Records what the controller asks the HUD / ripple / help layer to show."""

    def __init__(self):
        self.hud, self.ripples, self.help = None, [], False

    def hud_state(self, state):
        self.hud = state

    def hud_follow(self):
        pass

    def ripple(self, x, y, kind="grid"):
        self.ripples.append((x, y, kind))

    def help_visible(self):
        return self.help

    def toggle_help(self):
        self.help = not self.help

    def hide_help(self):
        self.help = False


class Base(unittest.TestCase):
    ANIMATE_MS = 0                  # instant grid jumps unless a test wants the glide

    def setUp(self):
        self.cfg = vm.load_config()
        self.cfg["theme"]["animate_ms"] = self.ANIMATE_MS
        self.mouse = FakeMouse()
        self.overlay = vm.GridOverlay(self.cfg)
        self.grab = FakeGrab()
        self.fx = FakeFx()
        self.ctl = vm.Controller(self.cfg, self.overlay, FakeNotifier(), self.mouse, self.grab, self.fx)

    def tearDown(self):
        self.ctl.shutdown()
        self.overlay.hide()

    def press(self, name):
        self.ctl._on_key(self.ctl.gen, key(name), True)

    def release(self, name):
        self.ctl._on_key(self.ctl.gen, key(name), False)

    def tap(self, name):
        self.press(name)
        self.release(name)

    def type(self, *names):
        for n in names:
            self.tap(n)

    @property
    def suppressing(self):
        return self.grab.active


class IdleTests(Base):
    def test_shifted_key_released_under_other_name_does_not_stick(self):
        # Shift+minus typed with Shift let go first: X11 reports '_' down, '-' up
        self.press("shift"); self.ctl._on_key(self.ctl.gen, K.KeyCode("_", code=20), True)
        self.release("shift"); self.ctl._on_key(self.ctl.gen, K.KeyCode("-", code=20), False)
        self.assertEqual(self.ctl.held, set())
        self.tap("shift")
        self.assertEqual(self.ctl.mode, "grid")

    def test_starts_idle_and_passes_keys_through(self):
        self.assertEqual(self.ctl.mode, "idle")
        self.assertFalse(self.suppressing)
        self.type("a", "m", "space", "esc")
        self.assertEqual(self.ctl.mode, "idle")
        self.assertEqual(self.mouse.calls, [])

    def test_shift_tap_opens_grid(self):
        self.tap("shift")
        self.assertEqual(self.ctl.mode, "grid")
        self.assertTrue(self.suppressing)
        self.assertTrue(self.overlay.isVisible())

    def test_right_shift_toggles_grid(self):
        self.tap("shift_r")
        self.assertEqual(self.ctl.mode, "grid")
        self.type("a", "m")
        pos = self.mouse.position()
        self.tap("shift_r")
        self.assertEqual(self.ctl.mode, "idle")
        self.assertFalse(self.suppressing)
        self.assertEqual(self.mouse.position(), pos)      # pointer stays put

    def test_right_shift_from_free_opens_grid(self):
        self.tap("ctrl")
        self.tap("shift_r")
        self.assertEqual(self.ctl.mode, "grid")

    def test_shift_used_for_typing_is_not_a_tap(self):
        self.press("shift"); self.tap("a"); self.release("shift")
        self.assertEqual(self.ctl.mode, "idle")

    def test_long_shift_hold_is_not_a_tap(self):
        self.press("shift"); QTest.qWait(self.cfg["tap_threshold_ms"] + 60); self.release("shift")
        self.assertEqual(self.ctl.mode, "idle")

    def test_ctrl_tap_toggles_free_mode(self):
        self.tap("ctrl")
        self.assertEqual(self.ctl.mode, "free")
        self.tap("ctrl")
        self.assertEqual(self.ctl.mode, "idle")
        self.assertFalse(self.suppressing)

    def test_listener_never_suppresses(self):
        self.tap("shift")
        self.assertEqual(self.ctl.mode, "grid")
        self.assertFalse(K.listeners[-1].suppress)
        self.assertIs(self.ctl.listener, K.listeners[-1])   # same listener all session

    def test_grab_failure_keeps_idle(self):
        self.grab.fail = True
        self.tap("shift")
        self.assertEqual(self.ctl.mode, "idle")
        self.assertFalse(self.overlay.isVisible())
        self.tap("ctrl")
        self.assertEqual(self.ctl.mode, "idle")

    def test_listener_thread_events_arrive_on_gui_thread(self):
        seen = []
        self.ctl.key_event.connect(lambda *a: seen.append(threading.current_thread() is threading.main_thread()))
        threading.Thread(target=lambda: K.listeners[-1].on_press(key("q"))).start()
        QTest.qWait(100)
        self.assertEqual(seen, [True])

    def test_disabled_ignores_hotkeys(self):
        self.ctl.set_enabled(False)
        self.tap("shift")
        self.assertEqual(self.ctl.mode, "idle")


class GridTests(Base):
    def setUp(self):
        super().setUp()
        self.tap("shift")

    def test_two_letters_move_to_cell_center(self):
        self.type("b", "c")
        self.assertEqual(self.mouse.calls[-1], ("move_to", *self.overlay.cell_center(1, 2)))

    def test_subgrid_key_refines(self):
        self.type("b", "c", "5")
        self.assertEqual(self.mouse.calls[-1], ("move_to", *self.overlay.sub_center(4)))

    def test_more_digits_zoom_into_the_picked_box(self):
        o = self.overlay
        self.type("b", "c", "5", "6")                      # centre box, then its right box
        cx, cy = o.sub_center(4)
        step = o.sub_size / 3
        name, x, y = self.mouse.calls[-1]
        self.assertEqual(name, "move_to")
        self.assertAlmostEqual(x, cx + step / 3, delta=1)  # one finer box to the right
        self.assertAlmostEqual(y, cy, delta=1)
        self.assertEqual(o.subs, [4, 5])

    def test_zoom_stops_at_the_deepest_level(self):
        o = self.overlay
        depth = o.max_sub_depth()
        self.assertEqual(depth, 3)                         # 96 px: steps of 32, 10.7, 3.6
        self.type("b", "c", *["5"] * depth, "1")
        self.assertEqual(len(o.subs), depth)
        self.assertEqual(o.subs[-1], 0)                    # last digit replaced, no deeper

    def test_backspace_steps_back_one_zoom_level(self):
        self.type("b", "c", "5", "6", "backspace")
        self.assertEqual(self.overlay.subs, [4])
        self.assertEqual(self.mouse.calls[-1], ("move_to", *self.overlay.sub_center(4)))

    def test_backspace_undoes_one_key(self):
        self.type("b", "c", "5", "backspace")
        self.assertEqual(self.mouse.calls[-1], ("move_to", *self.overlay.cell_center(1, 2)))
        self.tap("backspace")
        self.assertIsNone(self.overlay.cell)
        self.assertEqual(self.overlay.prefix, "b")
        self.tap("d")
        self.assertEqual(self.overlay.cell, (1, 3))

    def test_space_clicks_and_repeat_is_multi_click(self):
        self.type("b", "c", "space", "space")
        self.assertEqual(self.mouse.names().count("click"), 2)
        self.assertEqual(self.ctl.mode, "grid")            # still catching repeats
        QTest.qWait(self.cfg["multi_click_ms"] + 80)
        self.assertEqual(self.ctl.mode, "idle")
        self.assertFalse(self.suppressing)

    def test_shift_space_right_clicks(self):
        self.type("b", "c")
        self.press("shift"); self.tap("space"); self.release("shift")
        self.assertIn(("click", "right"), self.mouse.calls)
        self.assertEqual(self.ctl.mode, "idle")

    def test_right_click_releases_keyboard_before_clicking(self):
        seen = []
        real = self.mouse.click
        self.mouse.click = lambda b="left": (seen.append(self.grab.active), real(b))
        self.type("b", "c")
        self.press("shift"); self.tap("space"); self.release("shift")
        self.assertEqual(seen, [False])                    # menu can take the keyboard

    def start_drag(self):
        self.type("b", "c")
        start = self.mouse.pos
        self.press("alt"); self.tap("space"); self.release("alt")
        self.assertIn(("down", "left"), self.mouse.calls)
        self.assertTrue(self.ctl.dragging)
        QTest.qWait(150)                                   # let the start nudge finish
        self.assertEqual(self.mouse.pos, start)

    def test_drag_start_nudges_pointer_out_and_back(self):
        self.start_drag()
        i = self.mouse.calls.index(("down", "left"))
        start = self.overlay.cell_center(1, 2)             # where the button went down
        xs = [c[1] for c in self.mouse.calls[i + 1:] if c[0] == "move_to"]
        self.assertGreaterEqual(max(xs) - start[0], 10)     # past the usual drag threshold
        self.assertEqual(xs[-1], start[0])

    def settle(self):
        g = self.cfg["grid"]
        QTest.qWait(g["drag_glide_ms"] + g["drop_wait_ms"] + 150)

    def test_alt_space_drags_to_second_cell(self):
        self.start_drag()
        self.type("x", "y")
        self.settle()
        self.assertEqual(self.mouse.calls[-1], ("move_to", *self.overlay.cell_center(23, 24)))
        self.tap("space")
        self.assertEqual(self.ctl.mode, "grid")            # hovering before the drop
        self.settle()
        self.assertEqual(self.mouse.calls[-1], ("up", "left"))
        self.assertEqual(self.ctl.mode, "idle")
        self.assertFalse(self.ctl.dragging)

    def test_drag_glides_in_steps_not_one_jump(self):
        self.start_drag()
        start = self.mouse.pos
        n0 = len(self.mouse.calls)
        self.type("x", "y")
        self.settle()
        moves = [c for c in self.mouse.calls[n0:] if c[0] == "move_to"]
        self.assertGreaterEqual(len(moves), 5)
        target = self.overlay.cell_center(23, 24)
        self.assertEqual(moves[-1][1:], target)
        # every step is a fraction of the way, none is the full jump
        full = abs(target[0] - start[0]) + abs(target[1] - start[1])
        step = abs(moves[0][1] - start[0]) + abs(moves[0][2] - start[1])
        self.assertLess(step, full / 2)

    def test_drop_wiggles_and_hovers_on_target(self):
        self.start_drag()
        self.type("x", "y")
        self.tap("space")                                  # drop while still gliding
        self.settle()
        tx, ty = self.overlay.cell_center(23, 24)
        tail = self.mouse.calls[-4:]
        self.assertEqual(tail, [("move_to", tx + 3, ty), ("move_to", tx - 3, ty),
                                ("move_to", tx, ty), ("up", "left")])

    def test_keys_ignored_while_dropping(self):
        self.start_drag()
        self.type("x", "y")
        self.tap("space")
        self.type("a", "a")                                # must not retarget the drop
        self.settle()
        self.assertEqual(self.mouse.pos, self.overlay.cell_center(23, 24))
        self.assertEqual(self.mouse.names().count("up"), 1)

    def test_esc_mid_drag_drops_here(self):
        self.start_drag()
        here = self.mouse.pos
        self.tap("esc")
        self.settle()
        self.assertEqual(self.mouse.calls[-1], ("up", "left"))
        self.assertEqual(self.mouse.pos, here)             # not restored to the start
        self.assertEqual(self.ctl.mode, "idle")

    def test_ctrl_tap_carries_drag_into_free_mode(self):
        self.start_drag()
        self.type("x", "y")
        self.tap("ctrl")
        self.assertEqual(self.ctl.mode, "free")
        self.assertEqual(self.mouse.pos, self.overlay.cell_center(23, 24))
        self.assertIn("left", self.ctl.buttons_down)
        self.assertNotIn(("up", "left"), self.mouse.calls)
        self.tap(",")                                      # scroll while still holding
        self.assertIn(("scroll", -1), self.mouse.calls)
        self.tap("space")                                  # Space drops
        QTest.qWait(100)
        self.assertEqual(self.mouse.calls[-1], ("up", "left"))
        self.assertNotIn("left", self.ctl.buttons_down)

    def test_esc_restores_pointer(self):
        self.type("b", "c", "esc")
        self.assertEqual(self.mouse.pos, (10, 10))
        self.assertEqual(self.ctl.mode, "idle")
        self.assertFalse(self.overlay.isVisible())

    def test_alt_tap_keeps_pointer(self):
        self.type("b", "c")
        self.tap("alt")
        self.assertEqual(self.mouse.pos, self.overlay.cell_center(1, 2))
        self.assertEqual(self.ctl.mode, "idle")

    def test_shift_tap_cycles_monitor(self):
        self.tap("shift")
        self.assertEqual(self.ctl.mode, "grid")
        self.assertEqual(self.ctl.screen_idx, 1 % len(QApplication.screens()))

    def test_ctrl_tap_switches_to_free(self):
        self.tap("ctrl")
        self.assertEqual(self.ctl.mode, "free")


class FreeTests(Base):
    def setUp(self):
        super().setUp()
        self.ctl.tick.setInterval(10_000)   # drive motion by hand with step()
        self.tap("ctrl")

    def run_steps(self, n=60, dt=0.008):
        for _ in range(n):
            self.ctl.step(dt)

    def moved_x(self):
        return sum(c[1] for c in self.mouse.calls if c[0] == "move_by")

    def test_hold_l_moves_right(self):
        self.press("l"); self.run_steps(); self.release("l")
        self.assertGreater(self.moved_x(), 100)

    def test_boost_keys_stack_and_slow_key_slows(self):
        def distance(*mods):
            self.mouse.calls.clear()
            self.ctl.vel = [0.0, 0.0]
            for m in mods:
                self.press(m)
            self.press("l"); self.run_steps(); self.release("l")
            for m in mods:
                self.release(m)
            return self.moved_x()
        plain, one, two, slow = distance(), distance("s"), distance("s", "d"), distance("a")
        self.assertLess(plain, one)
        self.assertLess(one, two)
        self.assertLess(slow, plain)

    def test_space_is_button_down_up(self):
        self.press("space")
        self.assertEqual(self.mouse.calls[-1], ("down", "left"))
        self.release("space")
        QTest.qWait(80)
        self.assertEqual(self.mouse.calls[-1], ("up", "left"))

    def test_autorepeat_does_not_reclick(self):
        self.press("space"); self.release("space"); self.press("space")   # X11 repeat pair
        QTest.qWait(80)
        self.assertEqual(self.mouse.names().count("down"), 1)
        self.assertNotIn("up", self.mouse.names())

    def test_scroll_keys(self):
        self.tap("m")
        self.tap(",")
        self.press("."); self.run_steps(20); self.release(".")
        self.run_steps(1)
        self.assertIn(("scroll", 1), self.mouse.calls)
        self.assertIn(("scroll", -1), self.mouse.calls)
        self.assertTrue(any(c[0] == "hscroll" and c[1] < 0 for c in self.mouse.calls))

    def test_esc_exits_and_releases_buttons(self):
        self.press("space")
        self.press("esc")
        self.assertEqual(self.ctl.mode, "idle")
        self.assertIn(("up", "left"), self.mouse.calls)
        self.assertIsNone(self.ctl.notify.badge_text)


class WindowsBackendTests(unittest.TestCase):
    """Win32KeyboardGrab drives pynput's per-event suppress flag."""

    def setUp(self):
        self.cfg = vm.load_config()
        self.grab = vm.Win32KeyboardGrab()
        self.overlay = vm.GridOverlay(self.cfg)
        self.ctl = vm.Controller(self.cfg, self.overlay, FakeNotifier(), FakeMouse(), self.grab)
        self.listener = self.ctl.listener

    def tearDown(self):
        self.ctl.shutdown()
        self.overlay.hide()

    def tap(self, name):
        self.ctl._on_key(self.ctl.gen, key(name), True)
        self.ctl._on_key(self.ctl.gen, key(name), False)

    def test_idle_lets_keys_through(self):
        self.assertFalse(self.listener.suppress)

    def test_grid_and_free_block_keys_then_release(self):
        self.tap("shift")
        self.assertEqual(self.ctl.mode, "grid")
        self.assertTrue(self.listener.suppress)
        self.tap("esc")
        self.assertFalse(self.listener.suppress)
        self.tap("ctrl")
        self.assertTrue(self.listener.suppress)
        self.tap("ctrl")
        self.assertFalse(self.listener.suppress)

    def test_shutdown_releases(self):
        self.tap("shift")
        self.ctl.shutdown()
        self.assertFalse(self.listener.suppress)

    def test_windows_left_modifier_names(self):
        # pynput on Windows reports the left keys as ctrl_l / alt_l
        self.assertEqual(vm.key_id(K.Key.ctrl_l), "ctrl")
        self.assertEqual(vm.key_id(K.Key.alt_l), "alt")

    def test_platform_choice(self):
        self.assertIsInstance(vm.make_grab("win32"), vm.Win32KeyboardGrab)

    def test_windows_config_path(self):
        old = os.environ.get("APPDATA")
        os.environ["APPDATA"] = r"C:\Users\me\AppData\Roaming"
        try:
            path = vm.default_config_path("win32")
        finally:
            if old is None:
                del os.environ["APPDATA"]
            else:
                os.environ["APPDATA"] = old
        self.assertEqual(path.parts[-2:], ("vim_mouse", "config.yaml"))
        self.assertIn("Roaming", str(path))


class AnimationTests(Base):
    ANIMATE_MS = 80

    def test_grid_jump_glides_with_ease_out(self):
        self.tap("shift")
        n0 = len(self.mouse.calls)
        self.type("x", "y")
        QTest.qWait(200)
        moves = [c for c in self.mouse.calls[n0:] if c[0] == "move_to"]
        target = self.overlay.cell_center(23, 24)
        self.assertGreaterEqual(len(moves), 5)
        self.assertEqual(moves[-1][1:], target)
        first, second = moves[0][1] - 10, moves[1][1] - moves[0][1]
        last = moves[-1][1] - moves[-2][1]
        self.assertGreater(first, last)               # fast start, slow finish

    def test_click_mid_glide_lands_on_target(self):
        self.tap("shift")
        self.type("x", "y", "space")                  # Space before the glide is done
        i = self.mouse.calls.index(("click", "left"))
        self.assertEqual(self.mouse.calls[i - 1], ("move_to", *self.overlay.cell_center(23, 24)))

    def test_alt_tap_mid_glide_keeps_target(self):
        self.tap("shift")
        self.type("x", "y")
        self.tap("alt")
        QTest.qWait(150)
        self.assertEqual(self.mouse.pos, self.overlay.cell_center(23, 24))
        self.assertEqual(self.ctl.mode, "idle")

    def test_esc_mid_glide_restores_start(self):
        self.tap("shift")
        self.type("x", "y", "esc")
        QTest.qWait(150)
        self.assertEqual(self.mouse.pos, (10, 10))


class FeedbackTests(Base):
    def test_hud_shows_free_mode_and_clears_on_exit(self):
        self.tap("ctrl")
        self.assertEqual(self.fx.hud, ("FREE", "free", ()))
        self.tap("esc")
        self.assertIsNone(self.fx.hud)

    def test_hud_shows_speed_and_held_buttons(self):
        self.tap("ctrl")
        self.press("s"); self.press("d"); self.ctl.step(0.01)
        self.assertEqual(self.fx.hud[0], "FREE · fast+")
        self.release("s"); self.release("d"); self.press("a"); self.ctl.step(0.01)
        self.assertEqual(self.fx.hud[0], "FREE · slow")
        self.release("a")
        self.press("r"); self.ctl.step(0.01)
        self.assertEqual(self.fx.hud[2], ("R",))
        self.press("space"); self.ctl.step(0.01)
        self.assertEqual(self.fx.hud[:2], ("DRAG", "drag"))

    def test_drag_carried_into_free_mode_shows_drag(self):
        self.tap("shift"); self.type("b", "c")
        self.press("alt"); self.tap("space"); self.release("alt")
        QTest.qWait(150)
        self.tap("ctrl")
        self.assertEqual(self.fx.hud[0], "DRAG")

    def test_clicks_ripple_where_they_land(self):
        self.tap("shift"); self.type("b", "c", "space")
        self.assertEqual(self.fx.ripples[-1], (*self.overlay.cell_center(1, 2), "grid"))
        QTest.qWait(self.cfg["multi_click_ms"] + 80)
        self.tap("shift"); self.type("d", "e")
        self.press("shift"); self.tap("space"); self.release("shift")
        self.assertEqual(self.fx.ripples[-1][2], "drag")      # right click has its own colour

    def test_grid_drag_records_start_for_the_line(self):
        self.tap("shift"); self.type("b", "c")
        self.press("alt"); self.tap("space"); self.release("alt")
        self.assertEqual(self.overlay.drag_from, self.overlay.cell_center(1, 2))
        self.type("x", "y"); self.tap("space")
        QTest.qWait(500)
        self.assertIsNone(self.overlay.drag_from)

    def test_help_toggles_in_grid_and_esc_closes_only_help(self):
        self.tap("shift")
        self.tap("?")
        self.assertTrue(self.fx.help)
        self.tap("esc")
        self.assertFalse(self.fx.help)
        self.assertEqual(self.ctl.mode, "grid")               # Esc closed the sheet, not the grid
        self.tap("?"); self.tap("?")
        self.assertFalse(self.fx.help)

    def test_help_in_free_mode_and_hidden_on_exit(self):
        self.tap("ctrl")
        self.tap("?")
        self.assertTrue(self.fx.help)
        self.tap("ctrl")                                      # leave free mode
        self.assertFalse(self.fx.help)


class DrawingTests(unittest.TestCase):
    """Render every overlay state offscreen: catches paint-time errors."""

    def render(self, w):
        w.resize(w.size() if w.width() > 50 else w.sizeHint())
        img = w.grab()
        self.assertFalse(img.isNull())
        return img

    def overlay(self, style="dark"):
        cfg = vm.load_config()
        cfg["theme"]["style"] = style
        o = vm.GridOverlay(cfg)
        o.setGeometry(0, 0, 1280, 720)
        return o

    def test_grid_states_render_dark_and_light(self):
        for style in ("dark", "light"):
            o = self.overlay(style)
            self.render(o)                                    # all labels
            o.type_key("b"); self.render(o)                   # row picked
            o.type_key("c"); self.render(o)                   # cell + subgrid + crosshair
            o.select_sub(4); self.render(o)
            o.select_sub(5); self.render(o)                   # zoomed 3x3
            o.select_sub(0); o.select_sub(8); self.render(o)  # deepest level, last pick replaced
            o.drag_from = (5, 5); self.render(o)              # drag line
            o.reset(); self.render(o)                         # drag line to the pointer

    def test_hud_help_ripple_and_toasts_render(self):
        cfg = vm.load_config()
        theme = vm.Theme(cfg)
        hud = vm.PointerHud(theme)
        hud.state = ("DRAG · fast", "drag", ("L", "R"))
        self.render(hud)
        self.render(vm.HelpSheet(cfg, theme))
        r = vm.Ripple(100, 100, theme.accent)
        r._step(0.5)
        self.render(r)
        n = vm.Notifier(theme)
        n.toast("hello", "warn", 10)
        n.badge("FREE", "free")
        n.badge(None)

    def test_toast_and_help_paint_their_panel(self):
        # the panel colour must reach the pixels, not just sit in a style sheet
        theme = vm.Theme()
        for w in (vm.Notifier(theme)._label("x", "free"), vm.HelpSheet(vm.load_config(), theme)):
            img = w.grab().toImage()
            c = QColor(img.pixel(w.width() // 2, 4))      # inside the panel, above the text
            self.assertLess(abs(c.red() - theme.panel.red()) + abs(c.blue() - theme.panel.blue()), 40, w)

    def test_hud_flips_near_screen_edges(self):
        hud = vm.PointerHud(vm.Theme())
        hud.state = ("FREE", "free", ())
        g = APP.primaryScreen().geometry()
        from PyQt5.QtGui import QCursor
        QCursor.setPos(g.right() - 5, g.bottom() - 5)
        hud.follow()
        if QCursor.pos().x() > g.right() - 50:          # offscreen platforms may ignore setPos
            self.assertEqual(hud.flip, (True, True))
            self.assertLessEqual(hud.geometry().right(), g.right() + hud.R + hud.PAD)
        QCursor.setPos(g.center())
        hud.follow()
        if abs(QCursor.pos().x() - g.center().x()) < 5:
            self.assertEqual(hud.flip, (False, False))

    def test_help_sheet_lists_remapped_keys(self):
        cfg = vm.load_config()
        cfg["free"]["left"] = "y"
        html = vm.key_sheet_html(cfg, vm.Theme(cfg))
        self.assertIn("y j k l", html)
        self.assertIn("Backspace", html)
        self.assertNotIn("backSpace", html)


class ConfigTests(unittest.TestCase):
    def test_version_flag(self):
        import io, contextlib
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(vm.main(["vim_mouse", "--version"]), 0)
        self.assertEqual(out.getvalue().strip(), f"vim_mouse {vm.__version__}")

    def test_load_config_returns_a_copy(self):
        cfg = vm.load_config()
        cfg["theme"]["dim"] = 0.9
        cfg["grid"]["rows"] = 3
        self.assertEqual(vm.load_config()["theme"]["dim"], vm.DEFAULT_CONFIG["theme"]["dim"])
        self.assertEqual(vm.DEFAULT_CONFIG["grid"]["rows"], 26)

    def test_theme_falls_back_on_bad_values(self):
        cfg = vm.load_config()
        cfg["theme"].update(accent="not-a-colour", dim="lots", style="light")
        t = vm.Theme(cfg)
        self.assertEqual(t.accent.name(), vm.DEFAULT_CONFIG["theme"]["accent"])
        self.assertFalse(t.dark)
        self.assertEqual(t.tint.alpha(), int(255 * vm.DEFAULT_CONFIG["theme"]["dim"]))

    def test_key_names_normalise(self):
        self.assertEqual(vm.norm("shift_l"), "shift")
        self.assertEqual(vm.norm("Shift"), "shift")
        self.assertEqual(vm.norm("A"), "a")
        self.assertEqual(vm.key_id(K.Key.shift_l), "shift")
        self.assertEqual(vm.key_id(K.KeyCode("H")), "h")

    def test_user_config_merges_over_defaults(self):
        import tempfile
        with tempfile.NamedTemporaryFile("w", suffix=".yaml", delete=False) as f:
            f.write("free:\n  base_speed: 300\ngrid:\n  rows: 10\n")
        cfg = vm.load_config(f.name)
        os.unlink(f.name)
        self.assertEqual(cfg["free"]["base_speed"], 300)
        self.assertEqual(cfg["free"]["left"], "h")
        self.assertEqual(cfg["grid"]["rows"], 10)

    def test_bad_grid_keys_fall_back(self):
        import tempfile
        with tempfile.NamedTemporaryFile("w", suffix=".yaml", delete=False) as f:
            f.write("grid:\n  keys: abc\n")
        cfg = vm.load_config(f.name)
        os.unlink(f.name)
        self.assertEqual(cfg["grid"]["keys"], vm.DEFAULT_CONFIG["grid"]["keys"])


if __name__ == "__main__":
    unittest.main(verbosity=1)
