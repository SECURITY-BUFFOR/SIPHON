import { computed, ref } from 'vue';
import { useDisplay } from 'vuetify';

export const WIDTHS = [
  { title: 'Desktop', width: 1280 },
  { title: 'Tablet', width: 768 },
  { title: 'Phone', width: 390 },
];
/** How wide pages are shown. It stays while the web interface is open. */
export const pageWidth = ref(WIDTHS[0].width);

/** On a small screen there is nothing to choose: a page takes all of it. */
export function usePageWidth() {
  const { width } = useDisplay();
  return computed(() => (width.value <= 860 ? undefined : pageWidth.value));
}
