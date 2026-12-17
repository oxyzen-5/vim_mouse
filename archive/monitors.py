import tkinter as tk
from screeninfo import get_monitors

class MonitorManager:
    def __init__(self):
        self.root = tk.Tk()
        self.monitors = get_monitors()
        self.current_monitor_index = 0
        self.setup_window()
        
    def setup_window(self):
        self.root.title("Monitor Switcher")
        self.root.attributes('-topmost', True)
        self.root.attributes('-alpha', 0.8)
        
        # Create a label to show current monitor
        self.monitor_label = tk.Label(
            self.root, 
            text="Monitor 1", 
            font=('Arial', 24),
            bg='black',
            fg='white',
            pady=20
        )
        self.monitor_label.pack(expand=True, fill='both')
        
        # Bind arrow keys
        self.root.bind('<Left>', lambda e: self.switch_monitor(-1))
        self.root.bind('<Right>', lambda e: self.switch_monitor(1))
        self.root.bind('<Escape>', lambda e: self.root.quit())
        
        # Position on first monitor
        self.position_on_current_monitor()
        
    def position_on_current_monitor(self):
        monitor = self.monitors[self.current_monitor_index]
        self.root.geometry(f"400x300+{monitor.x}+{monitor.y}")
        self.monitor_label.config(text=f"Monitor {self.current_monitor_index + 1}")
        
    def switch_monitor(self, direction):
        self.current_monitor_index = (self.current_monitor_index + direction) % len(self.monitors)
        self.position_on_current_monitor()
        
    def run(self):
        self.root.mainloop()

if __name__ == "__main__":
    app = MonitorManager()
    app.run()