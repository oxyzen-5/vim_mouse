from PyQt5.QtWidgets import *
from PyQt5.QtCore import *
from PyQt5.QtGui import *
from pynput import keyboard
import pyautogui
import sys
import threading
import time

class GridCell(QLabel):
    def __init__(self, text, parent=None):
        super().__init__(text, parent)
        self.setAlignment(Qt.AlignCenter)
        
        # Use system font
        font = QFont("Segoe UI", 14, QFont.Bold)  # Windows system font
        self.setFont(font)
        
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setWindowFlags(Qt.FramelessWindowHint)
        
        self.setStyleSheet("""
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
        """)

class SubGrid(QWidget):
    def __init__(self, parent):
        super().__init__(parent)
        # Set proper window flags for external displays
        self.setWindowFlags(
            Qt.FramelessWindowHint | 
            Qt.WindowStaysOnTopHint | 
            Qt.SubWindow |
            Qt.NoDropShadowWindowHint
        )
        # Force composition and transparency
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setAttribute(Qt.WA_NoSystemBackground)
        self.setAttribute(Qt.WA_DontCreateNativeAncestors)
        
        # Set layout
        self.layout = QGridLayout(self)
        self.layout.setSpacing(1)
        self.layout.setContentsMargins(1, 1, 1, 1)
        
        # Create labels with proper composition
        self.labels = {}
        for i in range(3):
            for j in range(3):
                num = i*3 + j + 1
                label = QLabel(str(num), self)  # Set parent explicitly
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
                self.layout.addWidget(label, i, j)
                self.labels[num] = label
        
        self.setFixedSize(70, 70)

    def showEvent(self, event):
        # Force raise and activation when shown
        super().showEvent(event)
        self.raise_()
        self.activateWindow()

    def get_subcell_position(self, number):
        if number in self.labels:
            label = self.labels[number]
            pos = label.mapToGlobal(label.rect().center())
            return pos.x(), pos.y()
        return None, None

class NotificationThread(QThread):
    show_signal = pyqtSignal(str)
    
    def __init__(self):
        super().__init__()
        self.running = True
        
    def run(self):
        while self.running:
            self.exec_()

class NotificationManager(QObject):
    MODE_STYLES = {
        'NORMAL': "color: rgb(0, 0, 0); background-color: rgba(255, 0, 0, 180);",
        'INSERT': "color: rgb(0, 0, 0); background-color: rgba(0, 255, 0, 180);",
        'MOUSE': "color: rgb(0, 0, 0); background-color: rgba(255, 255, 0, 180);"
    }

    def __init__(self):
        super().__init__()
        self._notifications = []
        self.thread = NotificationThread()
        self.thread.show_signal.connect(self._show_notification)
        self.thread.start()
        
    def show_notification(self, text):
        self.thread.show_signal.emit(text)
        
    def _show_notification(self, text):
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
        
        # Position
        notification.adjustSize()
        screen = QApplication.primaryScreen().geometry()
        x = (screen.width() - notification.width()) // 2
        notification.move(x, 20)
        
        # Store and show
        self._notifications.append(notification)
        notification.show()
        
        # Cleanup in main thread
        QTimer.singleShot(2000, lambda: self._cleanup_notification(notification))
    
    def _cleanup_notification(self, notification):
        if notification in self._notifications:
            notification.hide()
            notification.deleteLater()
            self._notifications.remove(notification)
            
    def cleanup(self):
        self.thread.running = False
        self.thread.quit()
        self.thread.wait()

class GridWindow(QMainWindow):
    def __init__(self):
        super().__init__(None, Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint)
        self.setAttribute(Qt.WA_TranslucentBackground)
        self.setWindowState(Qt.WindowFullScreen)
        self.hide()
        
        self.selected_cell = None  # Track selected cell
        # Create central widget and layout
        central = QWidget()
        self.setCentralWidget(central)
        layout = QGridLayout(central)
        
        # Create grid cells with tracking
        self.cells = {}
        for r in range(26):
            for c in range(26):
                cell_id = f"{chr(65+r)}{chr(65+c)}"
                label = GridCell(cell_id)
                layout.addWidget(label, r, c)
                self.cells[cell_id] = label
        
        # Create subgrid as child
        self.subgrid = SubGrid(self)
        self.subgrid.hide()
        self.app = QApplication.instance()  # Get Qt app instance
        self.notification_manager = NotificationManager()

    def closeEvent(self, event):
        # Clean shutdown when window closes
        self.hide()
        self.subgrid.hide()
        event.accept()

    def kill_app(self):
        self.hide()
        if self.subgrid:
            self.subgrid.hide()
        self.app.quit()
        sys.exit(0)  # Force exit

    def move_to_cell(self, cell_id):
        if cell_id in self.cells:
            # Reset previous cell if exists
            if self.selected_cell:
                self.selected_cell.setStyleSheet("""
                    QLabel {
                        color: rgba(255, 255, 255, 255);
                        background-color: rgba(0, 0, 0, 100);
                        border: 1px solid rgba(51, 51, 51, 150);
                        font-family: 'Segoe UI';
                    }
                    QLabel:hover {
                        background-color: rgba(255, 255, 0, 180);
                        color: rgba(0, 255, 0, 255);
                    }
                """)
            
            # Update selected cell
            cell = self.cells[cell_id]
            cell.setStyleSheet("""
                QLabel {
                    color: rgba(255, 255, 255, 0);
                    background-color: rgba(0, 0, 0, 0);
                    border: 1px solid rgba(51, 51, 51, 0);
                }
            """)
            self.selected_cell = cell
            
            # Get cell position
            pos = cell.mapToGlobal(cell.rect().center())
            return pos.x(), pos.y()
        return None, None

    def show_notification(self, text):
        self.notification_manager.show_notification(text)

class MouseController:
    def __init__(self):
        self.clicks_enabled = False
        
    def move_to(self, x, y):
        pyautogui.moveTo(x, y)

class KeyHandler:
    def __init__(self, grid_window, mouse):
        self.grid = grid_window
        self.mouse = mouse
        self.typed_buffer = ""
        self.win_pressed = False
        self.mode = 'NORMAL'
        self.esc_count = 0
        self.space_count = 0
        self.last_space_time = 0
        self.space_timeout = 0.5  # 500ms window for multiple clicks
        self.left_click_status = False
        self.listener = keyboard.Listener(
            on_press=self.on_press,
            on_release=self.on_release,
            suppress=True
        )
        self.listener.start()

    def manage_listener(self, suppress=True):
        if self.listener:
            self.listener.stop()
        self.listener = keyboard.Listener(
            on_press=self.on_press,
            on_release=self.on_release,
            suppress=suppress
        )
        self.listener.start()
        return False

    def on_press(self, key):
        try:
            # Handle space clicks
            if key == keyboard.Key.space and not self.win_pressed:
                current_time = time.time()
                
                # Reset counter if timeout
                if current_time - self.last_space_time > self.space_timeout:
                    self.space_count = 0
                
                self.space_count += 1
                self.last_space_time = current_time
                
                self.grid.subgrid.hide()
                self.grid.hide()
                # Execute mouse action based on count
                if self.space_count == 1:
                    if self.left_click_status:
                        pyautogui.mouseUp(button='left')
                        self.left_click_status = False
                    else:
                        pyautogui.click(button='left')
                elif self.space_count == 2:
                    pyautogui.doubleClick()
                elif self.space_count == 3:
                    pyautogui.click(button='right')
                    self.space_count = 0  # Reset after triple click
                return True

            # Handle Win key
            if key == keyboard.Key.cmd:
                self.win_pressed = True
                return True

            # Handle Win+Space to show grid
            if key == keyboard.Key.space and self.win_pressed:
                self.grid.show()
                return True

            # Handle subgrid number keys
            if self.grid.subgrid.isVisible() and hasattr(key, 'char'):
                if key.char and key.char.isdigit():
                    num = int(key.char)
                    if 1 <= num <= 9:
                        # Get position of selected subcell
                        x, y = self.grid.subgrid.get_subcell_position(num)
                        if x is not None and y is not None:
                            # Move mouse to subcell center
                            self.mouse.move_to(x, y)
                            # Hide grids after selection
                            # self.grid.subgrid.hide()
                            # self.grid.hide()
                            return True

            # Grid Navigation in Normal Mode
            if self.grid.isVisible():
                if hasattr(key, 'char') and key.char and key.char.isalpha():
                    self.typed_buffer += key.char.upper()
                    if len(self.typed_buffer) == 2:
                        cell_id = self.typed_buffer
                        if cell_id in self.grid.cells:
                            # Get cell position and move mouse
                            pos = self.grid.move_to_cell(cell_id)
                            if pos:
                                x, y = pos
                                self.mouse.move_to(x, y)
                                # Show subgrid at cell position
                                self.grid.subgrid.move(x - self.grid.subgrid.width()//2,
                                                     y - self.grid.subgrid.height()//2)
                                self.grid.subgrid.show()
                        self.typed_buffer = ""
                        return True

            # Mode switching
            if hasattr(key, 'char'):
                # Mouse mode
                # with letter 'm'
                # if key.char == 'm' and self.mode == 'NORMAL' and not self.grid.isVisible():

                if self.mode == 'NORMAL' and not self.grid.isVisible():
                    self.mode = 'MOUSE'
                    self.grid.show_notification("MOUSE MODE - HJKL:move F:click D:right S:double")
                    return True
                
                # Insert mode
                if key.char == 'i' and self.mode == 'MOUSE' and not self.grid.isVisible():
                    self.mode = 'INSERT'
                    self.grid.show_notification("INSERT MODE - ESC:exit")
                    return self.manage_listener(suppress=False)

            # Handle ESC
            if key == keyboard.Key.esc:
                self.grid.hide()
                if self.grid.subgrid:
                    self.grid.subgrid.hide()
                if self.mode != 'NORMAL':
                    self.mode = 'NORMAL'
                    self.grid.show_notification("NORMAL MODE - M:mouse I:insert")
                    return self.manage_listener(suppress=True)
                else:
                    self.esc_count += 1
                    if self.esc_count == 5:
                        self.grid.kill_app()
                        return False

            # Handle mouse mode
            if self.mode == 'MOUSE':
                if hasattr(key, 'char'):
                    if key.char == 'h':
                        pyautogui.moveRel(-10, 0)
                    elif key.char == 'l':
                        pyautogui.moveRel(10, 0)
                    elif key.char == 'j':
                        pyautogui.moveRel(0, 10)
                    elif key.char == 'k':
                        pyautogui.moveRel(0, -10)
                    elif key.char == 'f':
                        pyautogui.click()
                    elif key.char == 'd':
                        pyautogui.click(button='right')
                    elif key.char == 's':
                        pyautogui.doubleClick()
                    # mouse click and hold
                    elif key.char == 'a':
                        if self.left_click_status:
                            # print('left release')
                            pyautogui.mouseUp(button='left')
                            self.left_click_status = False
                            self.grid.show_notification("left release")
                        else:
                            # print('left press')
                            pyautogui.mouseDown(button='left')
                            self.left_click_status = True
                            self.grid.show_notification("left press")
                            
                return True

            # ...existing code...

        except AttributeError:
            pass
        return True

    def on_release(self, key):
        if key == keyboard.Key.cmd:
            self.win_pressed = False
        return True

    def cleanup(self):
        self.listener.stop()

def main():
    app = QApplication(sys.argv)
    window = GridWindow()
    mouse = MouseController()
    handler = KeyHandler(window, mouse)
    
    # Clean exit
    app.aboutToQuit.connect(handler.cleanup)
    
    window.show()
    sys.exit(app.exec_())

if __name__ == "__main__":
    main()