import tkinter as tk
import pyautogui
from pynput import keyboard
import threading
import time
import queue

# Global state
left_click_status = False
esc_count = 0

class MouseController:
    def __init__(self):
        self.click_count = 0
        self.clicks_enabled = False
        self.disable_timer = None
        self.left_click_status = left_click_status

    def handle_mouse_action(self, action):
        if action == 'h':
            pyautogui.moveRel(-10, 0)
        elif action == 'l':
            pyautogui.moveRel(10, 0)
        elif action == 'j':
            pyautogui.moveRel(0, 10)
        elif action == 'k':
            pyautogui.moveRel(0, -10)
        elif action == 'f':
            pyautogui.click()
        elif action == 'd':
            pyautogui.click(button='right')
        elif action == 's':
            pyautogui.doubleClick()
        elif action == 'a':
            global left_click_status
            if left_click_status:
                pyautogui.mouseUp(button='left')
                left_click_status = False
            else:
                pyautogui.mouseDown(button='left')
                left_click_status = True

class ModeNotification:
    def __init__(self):
        self.notification_queue = queue.Queue()
        self.running = True
        self.notification_window = None
        self.root = None
        
    def show_mode(self, mode):
        self.notification_queue.put(mode)
        
    def create_notification(self, text):
        if self.root:
            self.root.destroy()
        
        self.root = tk.Tk()
        self.root.withdraw()
        
        self.notification_window = tk.Toplevel(self.root)
        self.notification_window.overrideredirect(True)
        
        label = tk.Label(
            self.notification_window, 
            text=text,
            font=('Arial', 24),
            padx=20,
            pady=10
        )
        label.pack()
        
        # Center window
        self.notification_window.update_idletasks()
        width = self.notification_window.winfo_width()
        height = self.notification_window.winfo_height()
        x = (self.root.winfo_screenwidth() // 2) - (width // 2)
        y = 20
        self.notification_window.geometry(f'+{x}+{y}')
        
        self.notification_window.lift()
        self.root.after(2000, self.hide_notification)
        
    def hide_notification(self):
        if self.root:
            self.root.destroy()
            self.root = None
            
    def run_notification_window(self):
        while self.running:
            try:
                mode = self.notification_queue.get(timeout=0.1)
                self.create_notification(mode)
                if self.root:
                    self.root.mainloop()
            except queue.Empty:
                continue

class KeyHandler:
    def __init__(self):
        self.mouse = MouseController()
        self.mode_notification = ModeNotification()
        self.insert_mode = False
        self.esc_count = 0
        self.esc_timer = None
        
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
        return True

    def on_press(self, key):
        try:
            if key == keyboard.Key.esc:
                self.esc_count += 1
                if self.esc_count == 5:
                    if self.insert_mode:
                        self.insert_mode = False
                        self.mode_notification.show_mode('NORMAL')
                        return self.manage_listener(suppress=True)
                elif self.esc_count == 7:
                    self.mode_notification.show_mode('KILL')
                elif self.esc_count == 9:
                    return False

            elif hasattr(key, 'char'):
                if not self.insert_mode:
                    self.mouse.handle_mouse_action(key.char)
                elif key.char == 'i':
                    self.insert_mode = True
                    self.mode_notification.show_mode('INSERT')
                    return self.manage_listener(suppress=False)
                    
        except AttributeError:
            pass
        return True

    def on_release(self, key):
        if key == keyboard.Key.esc:
            if self.esc_timer:
                self.esc_timer.cancel()
            self.esc_timer = threading.Timer(2.0, self.reset_esc_count)
            self.esc_timer.start()
        return True
        
    def reset_esc_count(self):
        self.esc_count = 0

def main():
    handler = KeyHandler()
    try:
        handler.listener.join()
    except KeyboardInterrupt:
        handler.listener.stop()

if __name__ == "__main__":
    main()