import pdb
import tkinter as tk
import pyautogui
from pynput import keyboard
import threading
import time
from screeninfo import get_monitors
import queue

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

    def move_to(self, x, y):
        pyautogui.moveTo(x, y)

class KeyboardController:
    def __init__(self, grid_window, mouse_controller):
        self.grid_window = grid_window
        self.mouse = mouse_controller
        self.win_pressed = False
        self.esc_count = 0
        self.typed_buffer = ""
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
            if self.grid_window.current_subgrid and hasattr(key, 'char'):
                if key.char.isdigit() and '1' <= key.char <= '9':
                    number = int(key.char)
                    x, y = self.grid_window.current_subgrid.move_to_subcell(number)
                    self.mouse.move_to(x, y)
                    self.grid_window.current_subgrid.hide()  # Hide instead of destroy
                    # print(f"Moving to subcell {number}")
                    return True

            # Handle mouse mode
            if self.is_mouse_mode:
                return self.handle_mouse_mode(key)
                
            # Enter mouse mode
            if hasattr(key, 'char') and key.char == 'm' and self.grid_window.grid_visible == False and self.insert_mode == False:
                return self.handle_mouse_mode(key)
            
            # Enter insert mode
            if hasattr(key, 'char') and key.char == 'i' and self.grid_window.grid_visible == False and self.insert_mode == False:
                self.mode_notification.show_mode('INSERT')
                self.insert_mode = True
                return self.manage_listener(suppress=False)

            # Handle Windows key and Win+Space
            if key == keyboard.Key.cmd:
                self.win_pressed = True
                return
            if key == keyboard.Key.space and self.win_pressed:
                self.grid_window.show_grid(26, 26)
                return

            # Handle Space clicks
            if key == keyboard.Key.space and not self.win_pressed:
                if self.grid_window.current_subgrid:
                    self.grid_window.current_subgrid.hide()
                if self.grid_window.grid_visible:
                    self.grid_window.hide_grid()
                    self.mouse.enable_clicks()
                    threading.Timer(0.1, self.mouse.handle_click).start()
                elif self.mouse.clicks_enabled:
                    self.mouse.handle_click()

            # Handle Escape
            if key == keyboard.Key.esc:
                self.esc_count += 1
                if self.grid_window.current_subgrid:
                    self.grid_window.current_subgrid.hide()
                if self.grid_window.grid_visible:
                    self.grid_window.hide_grid()
                if self.esc_count == 2:
                    self.insert_mode = False
                    self.mode_notification.show_mode('NORMAL')
                    return self.manage_listener(suppress=True)
                elif self.esc_count == 4:
                    self.mode_notification.show_mode('KILL')
                elif self.esc_count == 10:
                    self.mode_notification.show_mode('KILL')
                    self.grid_window.kill_app()
                    return False

            # Handle typing for grid navigation
            if hasattr(key, 'char') and key.char and self.grid_window.grid_visible:
                if key.char.isalpha():
                    self.typed_buffer += key.char.upper()
                    if len(self.typed_buffer) == 2:
                        x, y = self.grid_window.move_to_cell(self.typed_buffer)
                        if x and y:
                            self.mouse.move_to(x, y)
                            self.typed_buffer = ""
                        return True


        except AttributeError:
            pass
        return True

    def on_release(self, key):
        if key == keyboard.Key.cmd:
            self.win_pressed = False
        
        # Reset counts after delay using threading
        if key == keyboard.Key.space and self.mouse.clicks_enabled:
            self.reset_timer_handler('space')
        elif key == keyboard.Key.esc:
            self.reset_timer_handler('esc')

class SubGrid:
    def __init__(self, subgrid_window):
        self.root = subgrid_window
        self.root.attributes('-topmost', True)
        self.root.attributes('-alpha', 0.7)
        self.root.overrideredirect(True)
        self.visible = False
        self.labels = {}
        
        # Create 3x3 grid once
        for i in range(3):
            self.root.grid_rowconfigure(i, weight=1)
            self.root.grid_columnconfigure(i, weight=1)
            for j in range(3):
                num = i*3 + j + 1
                label = tk.Label(
                    self.root,
                    text=str(num),
                    bg='black',
                    fg='white',
                    font=('Arial', 10, 'bold')
                )
                label.grid(row=i, column=j, sticky='nsew')
                self.labels[num] = label

    def reposition(self, parent_label):
        x = parent_label.winfo_rootx()
        y = parent_label.winfo_rooty()
        width = parent_label.winfo_width()
        height = parent_label.winfo_height()
        self.root.geometry(f"{width}x{height}+{x}+{y}")
        self.root.update_idletasks()

    def show(self, parent_label):
        self.reposition(parent_label)
        self.root.deiconify()
        self.root.lift()
        self.visible = True

    def hide(self):
        self.root.withdraw()
        self.visible = False

    def destroy(self):
        if self.root:
            self.root.destroy()
            self.root = None
        self.visible = False

    def move_to_subcell(self, number):
        try:
            if not (1 <= number <= 9) or not self.root:
                return None, None
                
            # Force window to update its geometry    
            self.root.update_idletasks()
            
            # Get current window position and size
            win_x = self.root.winfo_x()
            win_y = self.root.winfo_y()
            win_width = self.root.winfo_width()
            win_height = self.root.winfo_height()
            
            # Calculate cell dimensions
            cell_width = win_width // 3
            cell_height = win_height // 3
            
            # Calculate row and column
            row = (number - 1) // 3
            col = (number - 1) % 3
            
            # Calculate center of the target cell
            x = win_x + (col * cell_width) + (cell_width // 2)
            y = win_y + (row * cell_height) + (cell_height // 2)
            
            # print(f"Moving to cell {number} at ({x}, {y})")  # Debug
            return x, y
            
        except Exception as e:
            print(f"Error calculating position: {e}")
            return None, None

class GridWindow:
    def __init__(self):
        self.root = None
        self.label_dict = {}
        self.grid_visible = False
        self.cached_labels = None
        self.is_initialized = False
        self.colors = {
            'font': 'white',  # Red with full opacity
            'background': '#000000',
            'hover': '#00FF00',
            'hover_bg': '#FFFF00',
            'selected': '#FF0000',
            'window_alpha': 0.55,  # Window transparency
        }
        self.current_subgrid = None
        self.typed_buffer = ""

    def create_window(self):
        if self.root is None:
            self.root = tk.Tk()
            self.root.withdraw()
            # Initialize grid on first creation
            self.initialize_grid(26, 26)
            self.is_initialized = True
            # create subgrid
            self.subgrid_root = tk.Toplevel(self.root)
            self.subgrid_root.withdraw()

    def initialize_grid(self, rows, cols):
        # Configure window transparency
        self.root.attributes('-topmost', True)
        self.root.attributes('-fullscreen', True)
        self.root.attributes('-alpha', self.colors['window_alpha'])
        
        # Create and place all labels with full opacity text
        self.cached_labels = []
        for r in range(rows):
            self.root.rowconfigure(r, weight=1)
            row_labels = []
            for c in range(cols):
                self.root.columnconfigure(c, weight=1)
                cell_id = f"{chr(65+r)}{chr(65+c)}"  # Creates AA, AB, AC etc.
                label = tk.Label(
                    self.root, 
                    text=cell_id,
                    fg=self.colors['font'],
                    bg=self.colors['background'],
                    font=('Arial', 14, 'bold'),
                    relief='flat'  # Flat appearance for better transparency effect
                )
                label.grid(row=r, column=c, sticky='nsew')
                label.bind('<Enter>', self.handle_hover)
                label.bind('<Leave>', self.handle_leave)
                self.label_dict[cell_id] = label
                row_labels.append(label)
            self.cached_labels.append(row_labels)

    def show_grid(self, rows, cols):
        if not self.grid_visible:
            if not self.is_initialized:
                self.create_window()
            self.grid_visible = True
            self.root.deiconify()
            self.root.lift()

    def hide_grid(self):
        if self.grid_visible:
            self.grid_visible = False
            self.root.withdraw()

    def handle_hover(self, event):
        label = event.widget
        label.configure(
            fg=self.colors['hover'],
            bg=self.colors['hover_bg']
        )

    def handle_leave(self, event):
        label = event.widget
        label.configure(
            fg=self.colors['font'],
            bg=self.colors['background']
        )

    def move_to_cell(self, cell_id):
        if self.grid_visible and cell_id in self.label_dict:
            # Get selected label
            lbl = self.label_dict[cell_id]
            
            # Create and show subgrid
            if self.current_subgrid:
                self.current_subgrid.hide()
            
            self.current_subgrid = SubGrid(self.subgrid_root)
            self.current_subgrid.show(lbl)
            
            # Return cell center coordinates
            x = lbl.winfo_rootx() + lbl.winfo_width() // 2
            y = lbl.winfo_rooty() + lbl.winfo_height() // 2
            return x, y
            
        return None, None

    def kill_app(self):
        if self.root:
            self.root.quit()
            self.root.destroy()

    def start(self):
        self.create_window()
        self.root.mainloop()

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
            'KILL': ('KILL APP', '#2E2E2E', 'red'),
            'NORMAL': ('NORMAL MODE - M:mouse I:insert G:grid', '#2E2E2E', '#FFFFFF'),
            'Left pressed': ('Left pressed', 'yellow', 'red'),
            'Left released': ('Left released', 'yellow', 'red')
        }
        if mode in mode_styles:
            self.notification_queue.put(mode_styles[mode])

    def stop(self):
        self.running = False

if __name__ == "__main__":
    grid_window = GridWindow()
    mouse_controller = MouseController()
    keyboard_controller = KeyboardController(grid_window, mouse_controller)
    grid_window.start()