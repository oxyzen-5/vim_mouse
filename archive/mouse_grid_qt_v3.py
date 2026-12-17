"""
Vim-style keyboard mouse control - v3

Changes from v2:
  1. 'm' is required to enter MOUSE mode (any key used to trigger it).
     'i' enters INSERT from NORMAL or MOUSE, as the NORMAL notification says.
  2. Space no longer clicks while in INSERT mode.
  3. All Qt work runs on the GUI thread: the pynput listener only forwards
     key events through queued signals.
  4. Quitting uses QApplication.quit() on the GUI thread. The 5x ESC kill
     needs 5 consecutive presses (no other key, < 1 s apart).
  5. Space taps are counted first and acted on when the tap window closes:
     1 tap = left click, 2 = double click, 3 = right click (fires at once).
  6. The typed cell buffer is cleared whenever the grid is shown or hidden.
"""
import sys
import time

import pyautogui
from pynput import keyboard
from PyQt5.QtCore import QObject, Qt, QTimer, pyqtSignal
from PyQt5.QtGui import QFont
from PyQt5.QtWidgets import QApplication, QGridLayout, QLabel, QMainWindow, QWidget

WIN_KEYS = {keyboard.Key.cmd, keyboard.Key.cmd_l, keyboard.Key.cmd_r}

SPACE_TAP_WINDOW_MS = 500   # time allowed between space taps
ESC_KILL_COUNT = 5          # consecutive ESC presses in NORMAL mode to quit
ESC_KILL_GAP_S = 1.0        # max gap between those presses

CELL_STYLE = """
    QLabel {
        color: rgba(200, 200, 200, 255);
        background-color: rgba(0, 0, 0, 100);
        border: 1px solid rgba(51, 51, 51, 150);
        font-family: 'Segoe UI';
    }
    QLabel:hover {
        background-color: rgba(255, 255, 0, 180);
        color: rgba(0, 255, 0, 255);
    }
"""

SELECTED_CELL_STYLE = """
    QLabel {
        color: rgba(255, 255, 255, 0);
        background-color: rgba(0, 0, 0, 0);
        border: 1px solid rgba(51, 51, 51, 0);
    }
"""


class GridCell(QLabel):
    def __init__(self, text, parent=None):
        super().__init__(text, parent)
        self.setAlignment(Qt.AlignCenter)
        self.setFont(QFont("Segoe UI", 14, QFont.Bold))
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setWindowFlags(Qt.FramelessWindowHint)
        self.setStyleSheet(CELL_STYLE)


class SubGrid(QWidget):
    def __init__(self, parent):
        super().__init__(parent)
        self.setWindowFlags(
            Qt.FramelessWindowHint
            | Qt.WindowStaysOnTopHint
            | Qt.SubWindow
            | Qt.NoDropShadowWindowHint
        )
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setAttribute(Qt.WA_NoSystemBackground)
        self.setAttribute(Qt.WA_DontCreateNativeAncestors)

        layout = QGridLayout(self)
        layout.setSpacing(1)
        layout.setContentsMargins(1, 1, 1, 1)

        self.labels = {}
        for i in range(3):
            for j in range(3):
                num = i * 3 + j + 1
                label = QLabel(str(num), self)
                label.setAlignment(Qt.AlignCenter)
                label.setFont(QFont("Segoe UI", 10, QFont.Bold))
                label.setStyleSheet("""
                    QLabel {
                        color: rgba(255, 0, 0, 255);
                        background-color: rgba(0, 0, 0, 100);
                        border: 1px solid rgba(51, 51, 51, 150);
                        padding: 2px;
                    }
                """)
                layout.addWidget(label, i, j)
                self.labels[num] = label

        self.setFixedSize(70, 70)

    def showEvent(self, event):
        super().showEvent(event)
        self.raise_()
        self.activateWindow()

    def get_subcell_position(self, number):
        label = self.labels.get(number)
        if label is None:
            return None
        pos = label.mapToGlobal(label.rect().center())
        return pos.x(), pos.y()


class NotificationManager(QObject):
    """Shows short-lived mode banners. Must only be used on the GUI thread."""

    MODE_STYLES = {
        'NORMAL': "color: rgb(0, 0, 0); background-color: rgba(255, 0, 0, 180);",
        'INSERT': "color: rgb(0, 0, 0); background-color: rgba(0, 255, 0, 180);",
        'MOUSE': "color: rgb(0, 0, 0); background-color: rgba(255, 255, 0, 180);",
    }

    def __init__(self):
        super().__init__()
        self._notifications = []

    def show_notification(self, text):
        mode = text.split()[0] if text else 'NORMAL'
        notification = QLabel()
        notification.setWindowFlags(Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint)
        notification.setAttribute(Qt.WA_TranslucentBackground, False)

        style = self.MODE_STYLES.get(mode, self.MODE_STYLES['NORMAL'])
        notification.setStyleSheet(f"""
            QLabel {{
                {style}
                border: 1px solid rgba(255, 255, 255, 100);
                padding: 10px;
                border-radius: 5px;
                font: bold 22px 'Segoe UI';
            }}
        """)
        notification.setText(text)
        notification.setAlignment(Qt.AlignCenter)

        notification.adjustSize()
        screen = QApplication.primaryScreen().geometry()
        notification.move((screen.width() - notification.width()) // 2, 20)

        self._notifications.append(notification)
        notification.show()
        QTimer.singleShot(2000, lambda: self._cleanup_notification(notification))

    def _cleanup_notification(self, notification):
        if notification in self._notifications:
            notification.hide()
            notification.deleteLater()
            self._notifications.remove(notification)


class GridWindow(QMainWindow):
    def __init__(self):
        super().__init__(None, Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint)
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setWindowState(Qt.WindowFullScreen)
        self.hide()

        self.selected_cell = None

        central = QWidget()
        self.setCentralWidget(central)
        layout = QGridLayout(central)

        self.cells = {}
        for r in range(26):
            for c in range(26):
                cell_id = f"{chr(65 + r)}{chr(65 + c)}"
                label = GridCell(cell_id)
                layout.addWidget(label, r, c)
                self.cells[cell_id] = label

        self.subgrid = SubGrid(self)
        self.subgrid.hide()
        self.notification_manager = NotificationManager()

    def closeEvent(self, event):
        self.hide()
        self.subgrid.hide()
        event.accept()

    def clear_selection(self):
        if self.selected_cell is not None:
            self.selected_cell.setStyleSheet(CELL_STYLE)
            self.selected_cell = None

    def move_to_cell(self, cell_id):
        """Mark cell_id as selected and return its global centre, or None."""
        cell = self.cells.get(cell_id)
        if cell is None:
            return None
        self.clear_selection()
        cell.setStyleSheet(SELECTED_CELL_STYLE)
        self.selected_cell = cell
        pos = cell.mapToGlobal(cell.rect().center())
        return pos.x(), pos.y()

    def show_notification(self, text):
        self.notification_manager.show_notification(text)


class MouseController:
    def move_to(self, x, y):
        pyautogui.moveTo(x, y)


class KeyHandler(QObject):
    """
    The pynput listener runs on its own thread. It only emits these signals;
    because this object lives on the GUI thread, the connected slots run there,
    so every widget call below is thread-safe.
    """

    key_pressed = pyqtSignal(object)
    key_released = pyqtSignal(object)

    def __init__(self, grid_window, mouse):
        super().__init__()
        self.grid = grid_window
        self.mouse = mouse
        self.typed_buffer = ""
        self.win_pressed = False
        self.mode = 'NORMAL'
        self.left_click_status = False

        self.esc_count = 0
        self.last_esc_time = 0.0

        self.space_count = 0
        self.tap_timer = QTimer(self)
        self.tap_timer.setSingleShot(True)
        self.tap_timer.setInterval(SPACE_TAP_WINDOW_MS)
        self.tap_timer.timeout.connect(self._flush_space_taps)

        self.key_pressed.connect(self._handle_press)
        self.key_released.connect(self._handle_release)

        self.listener = None
        self._start_listener(suppress=True)

    # ---- listener (pynput thread) -------------------------------------
    def _on_press(self, key):
        self.key_pressed.emit(key)
        return True

    def _on_release(self, key):
        self.key_released.emit(key)
        return True

    def _start_listener(self, suppress):
        if self.listener is not None:
            self.listener.stop()
        self.listener = keyboard.Listener(
            on_press=self._on_press,
            on_release=self._on_release,
            suppress=suppress,
        )
        self.listener.start()

    # ---- helpers (GUI thread) -----------------------------------------
    def _show_grid(self):
        self.typed_buffer = ""
        self.grid.show()

    def _hide_grid(self):
        self.typed_buffer = ""
        self.grid.subgrid.hide()
        self.grid.hide()
        self.grid.clear_selection()

    def _set_mode(self, mode, message):
        previous = self.mode
        self.mode = mode
        self.grid.show_notification(message)
        if (mode == 'INSERT') != (previous == 'INSERT'):
            # Keys pass through to other apps only in INSERT mode.
            self._start_listener(suppress=(mode != 'INSERT'))

    def _register_space_tap(self):
        self.space_count += 1
        self._hide_grid()
        if self.space_count >= 3:
            self.tap_timer.stop()
            self.space_count = 0
            pyautogui.click(button='right')
        else:
            self.tap_timer.start()   # (re)start the tap window

    def _flush_space_taps(self):
        count, self.space_count = self.space_count, 0
        if count == 1:
            if self.left_click_status:
                pyautogui.mouseUp(button='left')
                self.left_click_status = False
            else:
                pyautogui.click(button='left')
        elif count == 2:
            pyautogui.doubleClick()

    def _handle_esc(self):
        self._hide_grid()
        if self.mode != 'NORMAL':
            self.esc_count = 0
            self._set_mode('NORMAL', "NORMAL MODE - M:mouse I:insert")
            return
        now = time.monotonic()
        if now - self.last_esc_time > ESC_KILL_GAP_S:
            self.esc_count = 0
        self.esc_count += 1
        self.last_esc_time = now
        if self.esc_count >= ESC_KILL_COUNT:
            QApplication.quit()

    # ---- key handling (GUI thread) ------------------------------------
    def _handle_release(self, key):
        if key in WIN_KEYS:
            self.win_pressed = False

    def _handle_press(self, key):
        if key != keyboard.Key.esc:
            self.esc_count = 0

        ch = getattr(key, 'char', None)

        # Win key
        if key in WIN_KEYS:
            self.win_pressed = True
            return

        # Win+Space shows the grid
        if key == keyboard.Key.space and self.win_pressed:
            self._show_grid()
            return

        # Space clicks (never in INSERT mode, where space is just typing)
        if key == keyboard.Key.space and self.mode != 'INSERT':
            self._register_space_tap()
            return

        # ESC
        if key == keyboard.Key.esc:
            self._handle_esc()
            return

        # Subgrid digits
        if self.grid.subgrid.isVisible() and ch and ch.isdigit():
            pos = self.grid.subgrid.get_subcell_position(int(ch))
            if pos is not None:
                self.mouse.move_to(*pos)
            return

        # Grid navigation: two letters pick a cell
        if self.grid.isVisible():
            if ch and ch.isascii() and ch.isalpha():
                self.typed_buffer += ch.upper()
                if len(self.typed_buffer) == 2:
                    pos = self.grid.move_to_cell(self.typed_buffer)
                    self.typed_buffer = ""
                    if pos is not None:
                        x, y = pos
                        self.mouse.move_to(x, y)
                        sub = self.grid.subgrid
                        sub.move(x - sub.width() // 2, y - sub.height() // 2)
                        sub.show()
            return

        # Mode switching (grid hidden)
        if ch == 'm' and self.mode == 'NORMAL':
            self._set_mode('MOUSE', "MOUSE MODE - HJKL:move F:click D:right S:double")
            return
        if ch == 'i' and self.mode in ('NORMAL', 'MOUSE'):
            self._set_mode('INSERT', "INSERT MODE - ESC:exit")
            return

        # Mouse mode keys
        if self.mode == 'MOUSE' and ch:
            if ch == 'h':
                pyautogui.moveRel(-10, 0)
            elif ch == 'l':
                pyautogui.moveRel(10, 0)
            elif ch == 'j':
                pyautogui.moveRel(0, 10)
            elif ch == 'k':
                pyautogui.moveRel(0, -10)
            elif ch == 'f':
                pyautogui.click()
            elif ch == 'd':
                pyautogui.click(button='right')
            elif ch == 's':
                pyautogui.doubleClick()
            elif ch == 'a':  # toggle click-and-hold
                if self.left_click_status:
                    pyautogui.mouseUp(button='left')
                    self.left_click_status = False
                    self.grid.show_notification("left release")
                else:
                    pyautogui.mouseDown(button='left')
                    self.left_click_status = True
                    self.grid.show_notification("left press")

    def cleanup(self):
        self.tap_timer.stop()
        if self.left_click_status:
            pyautogui.mouseUp(button='left')
            self.left_click_status = False
        if self.listener is not None:
            self.listener.stop()


def main():
    app = QApplication(sys.argv)
    window = GridWindow()
    mouse = MouseController()
    handler = KeyHandler(window, mouse)
    app.aboutToQuit.connect(handler.cleanup)

    window.show()
    sys.exit(app.exec_())


if __name__ == "__main__":
    main()
