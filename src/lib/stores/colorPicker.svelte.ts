// The custom color picker opened from a menu's color row (folders, calendars).

export interface ColorPickerRequest {
  /** Where to open (the menu's corner). */
  x:       number;
  y:       number;
  current: string | null;
  pick:    (color: string | null) => void;
}

class ColorPickerStore {
  request = $state<ColorPickerRequest | null>(null);

  open(request: ColorPickerRequest) {
    this.request = request;
  }

  close() {
    this.request = null;
  }
}

export const colorPicker = new ColorPickerStore();
