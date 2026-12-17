"""Stand-in for pynput.mouse, for tests only."""
import enum


class Button(enum.Enum):
    left = 1
    middle = 2
    right = 3


class Controller:
    def click(self, button, count=1):
        pass

    def press(self, button):
        pass

    def release(self, button):
        pass

    def scroll(self, dx, dy):
        pass
