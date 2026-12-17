import pdb
from pynput import keyboard
from pynput.keyboard import Key, Controller
import pyautogui
from enum import Enum
import tkinter as tk
import threading
import queue

class Mode(Enum):
    INSERT = "Insert Mode"
    MOUSE = "Mouse Mode"
    NONE = "No Mode"

class KeyTracker:
    def __init__(self):
        self.current_mode = Mode.NONE
        self.root = tk.Tk()
        self.root.withdraw()
        self.notification_window = None
        self.notification_queue = queue.Queue()
        self.running = True
        self.keyboard = Controller()
        self.listener = None

    def show_notification(self, text):
        def create_notification():
            if self.notification_window:
                self.notification_window.destroy()
            
            self.notification_window = tk.Toplevel(self.root)
            self.notification_window.attributes('-topmost', True)
            self.notification_window.overrideredirect(True)
            
            screen_width = self.root.winfo_screenwidth()
            window_width = 500
            x = (screen_width - window_width) // 2
            
            self.notification_window.geometry(f'{window_width}x30+{x}+0')
            label = tk.Label(self.notification_window, text=text, bg='black', fg='white')
            label.pack(fill='both', expand=True)
            
            self.root.after(2000, lambda: self.notification_window.destroy() 
                           if self.notification_window else None)

        self.notification_queue.put(create_notification)

    def handle_mouse_mode(self, event):
        if event.name == 'h':
            pyautogui.moveRel(-10, 0)
        elif event.name == 'l':
            pyautogui.moveRel(10, 0)
        elif event.name == 'j':
            pyautogui.moveRel(0, 10)
        elif event.name == 'k':
            pyautogui.moveRel(0, -10)
        # return False

    def on_press(self, key):
        try:
            # Handle ESC key
            if key == Key.esc:
                self.current_mode = Mode.NONE
                self.show_notification("Press 'i' for Insert, 'm' for Mouse, 'q' to Quit")
                # return False

            # Handle mode selection in NONE mode
            if self.current_mode == Mode.NONE:
                if hasattr(key, 'char'):
                    if key.char == 'i':
                        self.current_mode = Mode.INSERT
                        self.show_notification(Mode.INSERT.value)
                    elif key.char == 'm':
                        self.current_mode = Mode.MOUSE
                        self.show_notification(Mode.MOUSE.value)
                    elif key.char == 'q':
                        self.stop()
                # return False
            # pdb.set_trace()
            # Let keys through only in INSERT mode
            return self.current_mode != Mode.INSERT
        except AttributeError:
            print('special key {0} pressed'.format(
            key))
            # return False

    def check_notifications(self):
        try:
            while True:
                notification_func = self.notification_queue.get_nowait()
                notification_func()
        except queue.Empty:
            pass
        if self.running:
            self.root.after(100, self.check_notifications)

    def start(self):
        self.listener = keyboard.Listener(
            on_press=self.on_press,
            suppress=False
        )
        self.listener.start()
        self.check_notifications()
        self.root.mainloop()

    def stop(self):
        self.running = False
        if self.listener:
            self.listener.stop()
        self.root.quit()

def main():
    tracker = KeyTracker()
    try:
        tracker.start()
    except KeyboardInterrupt:
        tracker.stop()

if __name__ == "__main__":
    main()
