// A row with the current one of several values. The values open in a menu beside it (PC) or in a sheet (phone).
import { useApp } from './app-context';
import { OptionRow, ValueRow } from './controls';
import { MenuItem } from './menu';

export interface Choice<T> {
  value: T;
  label: string;
}

interface ChoiceRowProps<T> {
  label: string;
  value: T;
  choices: readonly Choice<T>[];
  onChange: (value: T) => void;
  menu: boolean;
}

export function ChoiceRow<T extends string | null>({ label, value, choices, onChange, menu }: ChoiceRowProps<T>) {
  const { overlays } = useApp();
  const Option = menu ? MenuItem : OptionRow;

  const choose = (row: Element): void => {
    const options = (close: () => void) =>
      choices.map((choice) => (
        <Option
          key={choice.value}
          label={choice.label}
          selected={choice.value === value}
          onPress={() => {
            close();
            if (choice.value !== value) onChange(choice.value);
          }}
        />
      ));
    if (menu) {
      overlays.show('choice', options, row.getBoundingClientRect());
      return;
    }
    overlays.show('choice', (close) => (
      <div role="radiogroup" aria-label={label}>
        <h2 className="sheet-title">{label}</h2>
        {options(close)}
      </div>
    ));
  };

  const current = choices.find((choice) => choice.value === value);
  return <ValueRow label={label} value={current?.label ?? ''} onPress={choose} />;
}
