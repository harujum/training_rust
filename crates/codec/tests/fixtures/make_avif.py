"""Make AVIF fixtures with other implementations than the app's, plus reference PNGs."""
import io, sys, numpy as np, imagecodecs
from PIL import Image, ImageOps
out = sys.argv[1]
W, H = 37, 23
y, x = np.mgrid[0:H, 0:W]
def ramp(maxv, n):
    c = [x * maxv // (W - 1), y * maxv // (H - 1), (x + y) * maxv // (W + H - 2), maxv - x * maxv // (W - 1)]
    return np.stack(c[:n], -1)
def expand(a, bits):
    m = (1 << bits) - 1
    return ((a.astype(np.uint32) * 65535 + m // 2) // m).astype(np.uint16)
def save(name, avif, ref):
    open(f'{out}/{name}.avif', 'wb').write(avif)
    open(f'{out}/{name}.png', 'wb').write(imagecodecs.png_encode(ref))
def pil(img, **kw):
    b = io.BytesIO(); img.save(b, 'AVIF', **kw); return b.getvalue()
rgb = ramp(255, 3).astype(np.uint8)
a = pil(Image.fromarray(rgb), quality=90, subsampling='4:2:0')
save('avif_rgb8_420', a, np.asarray(Image.open(io.BytesIO(a)).convert('RGB')))
for name, n, bits in [('avif_rgb10', 3, 10), ('avif_rgba12', 4, 12)]:
    src = ramp((1 << bits) - 1, n).astype(np.uint16)
    a = imagecodecs.avif_encode(src, level=100, bitspersample=bits, pixelformat='yuv444', codec='aom')
    d = imagecodecs.avif_decode(a); print(name, d.dtype, d.shape, d.max(), 'exact', (d == src).all())
    save(name, a, expand(d, bits))
g = ramp(1023, 1)[..., 0].astype(np.uint16)
a = imagecodecs.avif_encode(g, level=100, bitspersample=10, pixelformat='yuv400', codec='aom')
d = imagecodecs.avif_decode(a); print('gray', d.shape, d.max(), abs(d.reshape(H, W, -1)[..., 0].astype(int) - g).max())
save('avif_gray10', a, expand(d.reshape(H, W, -1)[..., 0], 10))
for o in range(2, 9):
    im = Image.fromarray(rgb); ex = Image.Exif(); ex[0x112] = o
    a = pil(im, quality=95, subsampling='4:4:4', exif=ex.tobytes())
    im.info.clear(); im.getexif()[0x112] = o
    save(f'avif_orientation{o}', a, np.asarray(ImageOps.exif_transpose(im)))
f = [Image.fromarray(np.roll(rgb, i, 1)) for i in range(2)]
open(f'{out}/avif_animated.avif', 'wb').write(pil(f[0], save_all=True, append_images=f[1:]))
im = Image.fromarray(rgb)
open(f'{out}/avif_premultiplied.avif', 'wb').write(pil(Image.fromarray(ramp(255, 4).astype(np.uint8)), alpha_premultiplied=True))
