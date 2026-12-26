# Surface materials

Original 1024 px JPEG diffuse and OpenGL normal maps from [Poly Haven](https://polyhaven.com/license), released under CC0 1.0. The engine generates mipmaps on worker threads and applies biome tints, snow lines and slope masks in the spherical terrain mesh.

| Local base name | Source |
| --- | --- |
| coast_sand_01 | [Coast Sand 01](https://polyhaven.com/a/coast_sand_01) |
| grass_ground | [Grass Ground](https://polyhaven.com/a/grass_ground) |
| forest_ground_04 | [Forest Ground 04](https://polyhaven.com/a/forest_ground_04) |
| rock_face_03 | [Rock Face 03](https://polyhaven.com/a/rock_face_03) |
| aerial_grass_rock | [Aerial Grass Rock](https://polyhaven.com/a/aerial_grass_rock) |
| moon_01 | [Moon 01](https://polyhaven.com/a/moon_01) |
| rock_boulder_dry | [Rock Boulder Dry](https://polyhaven.com/a/rock_boulder_dry) |
| snow_02 | [Snow 02](https://polyhaven.com/a/snow_02) |

The suffixes are `_diff.jpg` and `_nor_gl.jpg`. The download path for each channel is `https://dl.polyhaven.org/file/ph-assets/Textures/jpg/1k/{base}/{base}_{channel}_1k.jpg`.

The two additional JPEG maps for branches are the diffuse and opacity channels of [Fir Tree 01](https://polyhaven.com/a/fir_tree_01) from Poly Haven (CC0 1.0). Source paths follow `https://dl.polyhaven.org/file/ph-assets/Models/jpg/1k/fir_tree_01/fir_tree_01_twig_{channel}_1k.jpg` with `diff` and `alpha`. Trees and grass are generated as game meshes on the sphere.

`strata.png` and `strata.wesl` are original Starforge assets (MIT). Run `python3 tools/voyage_strata.py` with NumPy and Pillow to regenerate the tile. It stores slopes in red and green, mineral cover in blue and gully occlusion in alpha. It is sampled as linear data.
