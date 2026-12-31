import { apiBlob, download } from '@/api/client';
import type { Attachment } from '@/api/types';
import { useSubmit } from '@/composables/submit';

/** Saves an attachment as a made-up person gets it. `url` is that of its email. */
export function useSample(url: () => string) {
  const { busy, submit } = useSubmit();
  async function sample(attachment: Attachment) {
    const got = await submit(() => apiBlob('POST', `${url()}/sample`, { attachment }));
    if (got) download(got.blob, got.filename ?? attachment.name);
  }
  return { busy, sample };
}
