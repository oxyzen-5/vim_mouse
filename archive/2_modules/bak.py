import pdb
import sys
import tkinter as tk
import pyautogui
from pynput import keyboard
import threading
import time
from screeninfo import get_monitors
import queue
import os

# os.environ['GRID_STATUS'] = str("False")

# os.environ.get('GRID_STATUS')

# print(os.environ.get('GRID_STATUS'))

# pdb.set_trace()

left_click_status = False

class MouseController:
    def __init__(self):
        self.click_count = 0
        self.clicks_enabled = False
        self.disable_timer = None
        self.left_click_status = left_click_status

    def enable_clicks(self):
        self.clicks_enabled = True
        self.click_count = 0
        if self.disable_timer:
            self.disable_timer.cancel()
        self.disable_timer = threading.Timer(2.0, self.disable_clicks)
        self.disable_timer.start()

    def disable_clicks(self):
        self.clicks_enabled = False
        self.click_count = 0

    def handle_click(self):
        if not self.clicks_enabled:
            return
            
        self.click_count += 1
        if self.click_count == 1:
            if self.left_click_status:
                        pyautogui.mouseUp(button='left')
                        self.left_click_status = False
                        left_click_status = False
            else:
                pyautogui.click(button='left')
        elif self.click_count == 2:
            pyautogui.doubleClick()
        elif self.click_count == 3:
            pyautogui.click(button='right')
            self.click_count = 0

class KeyboardController:
    def __init__(self,  mouse_controller):
        self.grid_window_status = os.environ.get('GRID_STATUS')
        self.mouse = mouse_controller
        self.esc_count = 0
        self.is_mouse_mode = False
        self.insert_mode = False
        self.left_click_status = left_click_status
        self.listener = keyboard.Listener(
            on_press=self.on_press,
            on_release=self.on_release, suppress=True
        )
        self.listener.start()
        self.reset_timer = None
        self.mode_notification = ModeNotification()
        self.last_esc_time = time.time()
        self.esc_timeout = 2.0  # Reset after 2 seconds

    def reset_counts(self, count_type):
        if count_type == 'esc':
            self.esc_count = 0

    def reset_timer_handler(self, count_type):
        if self.reset_timer:
            self.reset_timer.cancel()
        self.reset_timer = threading.Timer(0.5, self.reset_counts, args=(count_type,))
        self.reset_timer.start()

    def handle_mouse_mode(self, key):
        try:
            # Activate mouse mode
            if not self.is_mouse_mode:
                self.is_mouse_mode = True
                self.mode_notification.show_mode('MOUSE')
                return True

            # Handle movement in mouse mode
            if hasattr(key, 'char'):
                if key.char == 'h':
                    pyautogui.moveRel(-10, 0)
                elif key.char == 'l':
                    pyautogui.moveRel(10, 0)
                elif key.char == 'j':
                    pyautogui.moveRel(0, 10)
                elif key.char == 'k':
                    pyautogui.moveRel(0, -10)
                elif key.char == 'f':  # Left click
                    pyautogui.click()
                elif key.char == 'd':  # Right click
                    pyautogui.click(button='right')
                elif key.char == 's':  # Double click
                    pyautogui.doubleClick()
                 # mouse click and hold
                elif key.char == 'a':
                    if self.left_click_status:
                        # print('left release')
                        pyautogui.mouseUp(button='left')
                        self.left_click_status = False
                        left_click_status = False
                        self.mode_notification.show_mode("Left released")
                    else:
                        # print('left press')
                        pyautogui.mouseDown(button='left')
                        self.left_click_status = True
                        left_click_status = True
                        self.mode_notification.show_mode("Left pressed")

            # Exit mouse mode on ESC
            if key == keyboard.Key.esc:
                self.is_mouse_mode = False
                
            return True
        except AttributeError:
            return True

    def manage_listener(self, suppress=True):
        """
        Manages keyboard listener - stops existing and creates new
        Args:
            suppress: Boolean to control key suppression
        Returns:
            False to indicate listener change
        """
        # Stop current listener
        if self.listener:
            self.listener.stop()
        
        # Create new listener
        self.listener = keyboard.Listener(
            on_press=self.on_press,
            on_release=self.on_release,
            suppress=suppress
        )
        self.listener.start()
        return False

    def on_press(self, key):
        try:

            # Handle mouse mode
            if self.is_mouse_mode:
                return self.handle_mouse_mode(key)
                
            # Enter mouse mode
            if hasattr(key, 'char') and key.char == 'm' and self.grid_window_status == "False" and self.insert_mode == False:
                return self.handle_mouse_mode(key)
            
            # Enter insert mode
            if hasattr(key, 'char') and key.char == 'i' and self.grid_window_status == "False" and self.insert_mode == False:
                self.mode_notification.show_mode('INSERT')
                self.insert_mode = True
                return self.manage_listener(suppress=False)


            # Handle Escape
            if key == keyboard.Key.esc:
                current_time = time.time()
                if current_time - self.last_esc_time > self.esc_timeout:
                    self.esc_count = 0
                
                self.esc_count += 1
                self.last_esc_time = current_time

                if self.esc_count == 2:
                    self.insert_mode = False
                    self.mode_notification.show_mode('NORMAL')
                    return self.manage_listener(suppress=True)
                elif self.esc_count == 5:
                    self.mode_notification.show_mode('KILL (4 more)')
                elif self.esc_count == 7:
                    self.mode_notification.show_mode('KILL (2 more)')
                elif self.esc_count == 9:
                    self.mode_notification.show_mode('KILLED')
                    self.cleanup()
                    self.mode_notification.running = False
                    if self.mode_notification.root:
                        self.mode_notification.root.quit()
                    sys.exit(0)  # Force exit


        except AttributeError:
            pass
        return True

    def on_release(self, key):
        # Reset counts after delay using threading
        if key == keyboard.Key.esc:
            self.reset_timer_handler('esc')

    def cleanup(self):
        if self.listener:
            self.listener.stop()
        sys.exit(0)  # Force exit


class ModeNotification:
    def __init__(self):
        self.notification_queue = queue.Queue()
        self.running = True
        self.notification_window = None
        self.root = None
        self.retry_count = 3
        self.notification_thread = threading.Thread(target=self.run_notification_window)
        self.notification_thread.daemon = True
        self.notification_thread.start()

    def run_notification_window(self):
        try:
            self.root = tk.Tk()
            self.root.withdraw()

            while self.running:
                try:
                    mode_data = self.notification_queue.get(timeout=0.1)
                    if mode_data:
                        retry = self.retry_count
                        while retry > 0:
                            try:
                                self.display_notification(*mode_data)
                                break
                            except tk.TkError:
                                retry -= 1
                                time.sleep(0.1)
                    self.root.update()
                except queue.Empty:
                    self.root.update()
                except Exception as e:
                    print(f"Notification error: {e}")
                    time.sleep(0.1)
        except Exception as e:
            print(f"Thread error: {e}")

    def display_notification(self, text, bg='black', fg='white'):
        try:
            if self.notification_window:
                self.notification_window.destroy()

            self.notification_window = tk.Toplevel(self.root)
            self.notification_window.attributes('-topmost', True)
            self.notification_window.overrideredirect(True)

            screen_width = self.root.winfo_screenwidth()
            window_width = 500
            x = (screen_width - window_width) // 2
            
            self.notification_window.geometry(f'{window_width}x30+{x}+0')
            label = tk.Label(
                self.notification_window,
                text=text,
                bg=bg,
                fg=fg,
                font=('Arial', 12, 'bold')
            )
            label.pack(fill='both', expand=True)
            
            self.root.after(2000, self.clear_notification)
        except Exception as e:
            print(f"Display error: {e}")

    def clear_notification(self):
        try:
            if self.notification_window:
                self.notification_window.destroy()
                self.notification_window = None
        except Exception as e:
            print(f"Clear error: {e}")

    def show_mode(self, mode):
        mode_styles = {
            'MOUSE': ('MOUSE MODE - HJKL:move F:click D:right S:double', '#2E2E2E', '#FF9900'),
            'INSERT': ('INSERT MODE - ESC:exit', '#2E2E2E', '#00FFFF'),
            'KILL': ('KILL VIM KEYS', '#2E2E2E', 'red'),
            'NORMAL': ('NORMAL MODE - M:mouse I:insert G:grid', '#2E2E2E', '#FFFFFF'),
            'Left pressed': ('Left pressed', 'yellow', 'red'),
            'Left released': ('Left pressed', 'yellow', 'red')
        }
        if mode in mode_styles:
            self.notification_queue.put(mode_styles[mode])

    def stop(self):
        self.running = False


class KeyHandler:
    def __init__(self):
        self.insert_mode = False
        self.listener = keyboard.Listener(
            on_press=self.on_press,
            on_release=self.on_release,
            suppress=True
        )
        self.listener.start()

    def on_press(self, key):
        try:
            # Handle insert mode
            if hasattr(key, 'char') and key.char == 'i' and not self.insert_mode:
                self.insert_mode = True
                self.mode_notification.show_mode('INSERT')
                self.manage_listener(suppress=False)
                return True  # Continue execution
                
        except AttributeError:
            pass
        return True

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


def main():
    mouse_controller = MouseController()
    handler = KeyboardController(mouse_controller)
    try:
        handler.listener.join()
    except KeyboardInterrupt:
        handler.listener.stop()

if __name__ == "__main__":
    main()