import { inject, type ComputedRef, type InjectionKey } from 'vue';

export type Styles = Record<string, string | null>;
/** What the fields of the tab "Style" know about the look that they change. */
export type Look = {
  /** The value that is given here; empty when there is none, or when the elements differ. */
  own: (property: string) => string;
  differ: (property: string) => boolean;
  /** How it looks now, wherever that comes from. */
  seen: (property: string) => string;
  /** What counts more than the value given here. */
  beaten: (property: string) => { title: string; go: () => void } | null;
  set: (styles: Styles) => void;
  /** The company's colour, where it can be used. */
  company: ComputedRef<string | null>;
  /** Changes when the fields have to show again what is there. */
  again: ComputedRef<unknown>;
};
export const LOOK: InjectionKey<Look> = Symbol('look');
export const useLook = () => inject(LOOK)!;
/** The same sides of several things. */
export const SIDES = ['top', 'right', 'bottom', 'left'];
