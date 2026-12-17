import pdb
from pynput import keyboard
from pynput.keyboard import Key, Controller
import pyautogui
from enum import Enum
import tkinter as tk
import threading
import queue



# create a notification window to display messages

def show_notification(text):
    # Create root window
    root = tk.Tk()
    root.withdraw()
    
    # Create notification window
    notification = tk.Toplevel(root)
    notification.attributes('-topmost', True)
    notification.overrideredirect(True)
    
    # Calculate position
    screen_width = root.winfo_screenwidth()
    window_width = 500
    x = (screen_width - window_width) // 2
    notification.geometry(f'{window_width}x30+{x}+0')
    
    # Create label
    label = tk.Label(
        notification,
        text=text,
        bg='black',
        fg='white',
        font=('Arial', 12)
    )
    label.pack(fill='both', expand=True)
    
    # Auto dismiss after 2 seconds
    root.after(1000, notification.destroy)
    root.after(1100, root.destroy)  # Destroy root window shortly after
    
    root.mainloop()




# # The event listener will be running in this block
# with keyboard.Events() as events:
#     for event in events:
#         if event.key == keyboard.Key.esc:
#             break
#         else:
#             print('Received event {}'.format(event))
#             show_notification('Received event {}'.format(event))

# def on_press(key):
#     try:
#         print('alphanumeric key {0} pressed'.format(
#             key.char))
#         show_notification('alphanumeric key {0} pressed'.format(
#             key.char))
#     except AttributeError:
#         print('special key {0} pressed'.format(
#             key))
#         show_notification('special key {0} pressed'.format(
#             key))
#     if key == keyboard.Key.esc:
#         # Stop listener
#         return False

class Mode(Enum):
    INSERT = "Insert Mode"
    MOUSE = "Mouse Mode"
    NONE = "No Mode"


def kill_fun():
        # Stop listener
        print('Kill hotkey activated!')
        return False

hotkey = keyboard.HotKey(
    keyboard.HotKey.parse('<ctrl>+h'),
    kill_fun)

def on_press(key):
    global current_mode
            # Pass key press to hotkey
    hotkey.press(key)
    # pdb.set_trace()
    try:
        print('alphanumeric key {0} pressed'.format(
            key.char))
        show_notification('alphanumeric key {0} pressed'.format(
            key.char))
    except AttributeError:
        print('special key {0} pressed'.format(
            key))
        show_notification('special key {0} pressed'.format(
            key))


    if key == keyboard.Key.esc:
        # Stop listener
        current_mode = Mode.NONE
        show_notification("Press 'i' for Insert, 'm' for Mouse, 'q' to Quit")
        return False
    if key == hotkey.press(key):
        # Stop listener
        current_mode = Mode.NONE
        show_notification("hot key pressed")
        return False






with keyboard.Listener(on_press=on_press, suppress=True) as listener:
    listener.join()