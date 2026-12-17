import pdb
import tkinter as tk
import pyautogui
from pynput import keyboard
import threading
import time
from screeninfo import get_monitors

class MouseController:
    def __init__(self):
        self.click_count = 0
        self.clicks_enabled = False
        self.disable_timer = None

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
        self.listener = keyboard.Listener(
            on_press=self.on_press,
            on_release=self.on_release, suppress=True
        )
        self.listener.start()
        self.reset_timer = None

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

            # Exit mouse mode on ESC
            if key == keyboard.Key.esc:
                self.is_mouse_mode = False
                
            return True
        except AttributeError:
            return True

    def on_press(self, key):
        try:
            # Handle mouse mode
            if self.is_mouse_mode:
                return self.handle_mouse_mode(key)
                
            # Enter mouse mode
            if hasattr(key, 'char') and key.char == 'm' and self.grid_window.grid_visible == False and self.insert_mode == False:
                return self.handle_mouse_mode(key)
            
            # Enter insert mode
            if hasattr(key, 'char') and key.char == 'i' and self.grid_window.grid_visible == False:
                # Stop current suppressed listener
                if self.listener:
                    self.listener.stop()
                
                # Create new non-suppressing listener
                self.listener = keyboard.Listener(
                    on_press=self.on_press,
                    on_release=self.on_release,
                    suppress=False
                )
                self.listener.start()
                self.insert_mode = True
                return False
            

            # Handle Windows key and Win+Space
            if key == keyboard.Key.cmd:
                self.win_pressed = True
                return
            if key == keyboard.Key.space and self.win_pressed:
                self.grid_window.show_grid(26, 26)
                return

            # Handle Space clicks
            if key == keyboard.Key.space and not self.win_pressed:
                if self.grid_window.grid_visible:
                    self.grid_window.hide_grid()
                    self.mouse.enable_clicks()
                    threading.Timer(0.1, self.mouse.handle_click).start()
                elif self.mouse.clicks_enabled:
                    self.mouse.handle_click()

            # Handle Escape
            if key == keyboard.Key.esc:
                self.esc_count += 1
                self.grid_window.hide_grid()
                if self.esc_count == 2:
                    self.insert_mode = False
                    # Stop current non-suppressed listener
                    if self.listener:
                        self.listener.stop()
                    
                    # Create new suppressing listener
                    self.listener = keyboard.Listener(
                        on_press=self.on_press,
                        on_release=self.on_release,
                        suppress=True
                    )
                    self.listener.start()
                    return False
                elif self.esc_count == 4:
                    self.grid_window.kill_app()
                    return False

            # Handle typing for grid navigation
            if hasattr(key, 'char') and key.char and self.grid_window.grid_visible:
                if key.char.isalpha():
                    self.typed_buffer += key.char.upper()
                    if len(self.typed_buffer) == 2:
                        self.grid_window.move_to_cell(self.typed_buffer)
                        self.typed_buffer = ""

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

class GridWindow:
    def __init__(self):
        self.root = None
        self.label_dict = {}
        self.grid_visible = False
        self.cached_labels = None
        self.is_initialized = False
        self.colors = {
            'font': 'red',
            'background': 'black',
            'hover': '#00ff00',  # bright green
            'hover_bg': 'yellow',  # dark gray
            'selected': '#ff0000'  # bright red
        }

    def create_window(self):
        if self.root is None:
            self.root = tk.Tk()
            self.root.withdraw()
            # Initialize grid on first creation
            self.initialize_grid(26, 26)
            self.is_initialized = True

    def initialize_grid(self, rows, cols):
        # Configure window
        self.root.attributes('-topmost', True)
        self.root.attributes('-fullscreen', True)
        self.root.attributes('-alpha', 0.4)
        
        # Create and place all labels
        self.cached_labels = []
        for r in range(rows):
            self.root.rowconfigure(r, weight=1)
            row_labels = []
            for c in range(cols):
                self.root.columnconfigure(c, weight=1)
                label_text = chr(ord('A') + r) + chr(ord('A') + c)
                label = tk.Label(self.root, text=label_text, borderwidth=1, relief="solid",
                                 fg=self.colors['font'], bg=self.colors['background'],
                                 font=('Arial', 14, 'bold'), width=4, height=2)
                label.bind("<Enter>", self.handle_hover)
                label.bind("<Leave>", self.handle_leave)
                self.label_dict[label_text] = label
                label.grid(row=r, column=c, padx=2, pady=2, sticky="nsew")
                row_labels.append(label)
            self.cached_labels.append(row_labels)
        self.root.update_idletasks()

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
            # Highlight selected cell
            lbl = self.label_dict[cell_id]
            lbl.configure(fg=self.colors['selected'])
            x = lbl.winfo_rootx() + lbl.winfo_width() // 2
            y = lbl.winfo_rooty() + lbl.winfo_height() // 2
            keyboard_controller.mouse.move_to(x, y)
            # Reset color after brief delay
            self.root.after(200, lambda: lbl.configure(fg=self.colors['font']))

    def kill_app(self):
        if self.root:
            self.root.quit()
            self.root.destroy()

    def start(self):
        self.create_window()
        self.root.mainloop()

if __name__ == "__main__":
    grid_window = GridWindow()
    mouse_controller = MouseController()
    keyboard_controller = KeyboardController(grid_window, mouse_controller)
    grid_window.start()