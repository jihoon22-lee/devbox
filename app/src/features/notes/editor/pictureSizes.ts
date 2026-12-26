export interface PictureSize {
  width: number;
  height: number;
}
const sizes = new Map<string, PictureSize>();
export function pictureSize(docId: string, src: string): PictureSize | undefined {
  const key = JSON.stringify([docId, src]);
  const size = sizes.get(key);
  if (size) {
    sizes.delete(key);
    sizes.set(key, size);
  }
  return size;
}
export function keepPictureSize(docId: string, src: string, size: PictureSize): void {
  const key = JSON.stringify([docId, src]);
  sizes.delete(key);
  sizes.set(key, size);
  if (sizes.size > 500) sizes.delete(sizes.keys().next().value!);
}
