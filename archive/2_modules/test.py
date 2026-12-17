from pynput import keyboard
import pyautogui
import time
from tkinter import Tk

app = "tk"

while True:
    # get window title name
    # act_window = pyautogui.getActiveWindow()
    # act_status = act_window.title
    
    try:
        act_status=pyautogui.getWindowsWithTitle(app)[0].isActive
        print(act_status)
        time.sleep(2)
    except Exception as e:
        print(f"Error: {e}")