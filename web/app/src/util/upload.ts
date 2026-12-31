/** Files from Word and the others show pictures of these kinds only. */
export const ON_PAPER = ['image/png', 'image/jpeg'];
/** So many pixels a drawing without a size of its own gets. */
const DRAWN = 1200;

const addressOf = (file: File) =>
  new Promise<string>((done, failed) => {
    const reader = new FileReader();
    [reader.onload, reader.onerror] = [() => done(String(reader.result)), failed];
    reader.readAsDataURL(file);
  });

/** A picture that every kind of attachment can show. One of another kind becomes a PNG. */
export async function forPaper(file: File): Promise<File> {
  if (ON_PAPER.includes(file.type)) return file;
  try {
    const picture = new Image();
    picture.src = await addressOf(file);
    await picture.decode();
    const [width, height] = [picture.naturalWidth || DRAWN, picture.naturalHeight || DRAWN];
    // A drawing stays sharp at every size.
    const times = file.type === 'image/svg+xml' ? DRAWN / Math.max(width, height) : 1;
    const canvas = document.createElement('canvas');
    [canvas.width, canvas.height] = [width, height].map((n) => Math.max(1, Math.round(n * times)));
    canvas.getContext('2d')!.drawImage(picture, 0, 0, canvas.width, canvas.height);
    const made = await new Promise<Blob | null>((done) => canvas.toBlob(done, 'image/png'));
    if (!made) throw new Error();
    return new File([made], `${file.name.replace(/\.[a-z0-9]+$/i, '')}.png`, { type: 'image/png' });
  } catch {
    throw new Error('This picture cannot be read. Use a PNG or a JPEG.');
  }
}
