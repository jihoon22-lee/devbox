export interface PictureSize {
  width: number;
  height: number;
}

interface Entry {
  docId: string;
  src: string;
  size: PictureSize;
}

const sizes = new Map<string, Map<string, Entry>>();
const order = new Set<Entry>();
let latest: Entry | undefined;

function touch(entry: Entry) {
  // Consecutive estimates for the same picture already have the most recent slot.
  if (entry === latest) return;
  order.delete(entry);
  order.add(entry);
  latest = entry;
}

export function pictureSize(docId: string, src: string): PictureSize | undefined {
  const entry = sizes.get(docId)?.get(src);
  if (entry) touch(entry);
  return entry?.size;
}

export function keepPictureSize(docId: string, src: string, size: PictureSize): void {
  let pictures = sizes.get(docId);
  if (!pictures) {
    pictures = new Map();
    sizes.set(docId, pictures);
  }
  let entry = pictures.get(src);
  if (entry) entry.size = size;
  else {
    // A sliced address can retain the entire source. Copy it only on insertion.
    const address: string = JSON.parse(JSON.stringify(src));
    entry = { docId, src: address, size };
    pictures.set(address, entry);
  }
  touch(entry);
  if (order.size > 500) {
    const oldest = order.values().next().value!;
    order.delete(oldest);
    const entries = sizes.get(oldest.docId)!;
    entries.delete(oldest.src);
    if (!entries.size) sizes.delete(oldest.docId);
  }
}
