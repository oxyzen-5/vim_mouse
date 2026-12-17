import keyboard
import pyautogui
import time

def paste_with_arrows(repeat_times=245):
    try:
        time.sleep(0.5)
        for i in range(repeat_times):
            for _ in range(3):
                pyautogui.press('down')
                time.sleep(0.1)
            pyautogui.hotkey('ctrl', 'v')
            time.sleep(0.2)
            print(f"Completed iteration {i+1}/{repeat_times}")
    except Exception as e:
        print(f"Error during paste: {e}")

def on_hotkey():
    print("Ctrl+M detected, starting paste sequence...")
    paste_with_arrows()

def main():
    # Register Ctrl+M hotkey
    keyboard.add_hotkey('ctrl+m', on_hotkey)
    print("Press Ctrl+M to start pasting (ESC to exit)")
    
    # Wait for ESC to exit
    keyboard.wait('esc')
    print("Exiting...")

if __name__ == "__main__":
    main()