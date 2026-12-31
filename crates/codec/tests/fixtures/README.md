# テスト用画像

`*.heic` は合成画像（グラデーションと左上の赤い矩形、96×64）から macOS の `sips` で作成した。同名の `*.png` は、同じHEICを `sips` でデコードした基準画像。

- `rgb10.heic`: 16bit PNGから作成した10bit HEIC
- `rotated.heic`: 時計回り90度の `irot` と、同じ向きを示すEXIF（値6）の両方を持つ。`sips` は回転を適用せずに出力するため、基準画像は `sips -r 90` で回転させてある。回転を1回だけ適用すると一致する

実写真や個人情報は含まない。

`avif_*.avif` は合成画像（グラデーション、37×23）から `make_avif.py`（Pillowとimagecodecs。アプリとは別のビルド）で作成した。同名の `*.png` は、同じライブラリでデコードした基準画像。

- `avif_orientation2`〜`8`: EXIFの回転情報に相当する `irot` / `imir` を持つ。基準画像は、元画像をPillowで回転・反転したもの
- `avif_animated`、`avif_premultiplied`: 拒否することを確認するための画像
