"""Bake pixel-centred global elevation grids in metres. Requires GDAL + NumPy.
Run from starforge-bevy with /usr/bin/python3 tools/voyage_elevation.py <cache>
"""
import sys
from pathlib import Path
from urllib.request import urlretrieve

import numpy as np
from osgeo import gdal

cache = Path(sys.argv[1])
cache.mkdir(parents=True, exist_ok=True)
dest = Path('src/voyage/dem')
dest.mkdir(parents=True, exist_ok=True)


def fetch(name, url):
    path = cache / name
    if not path.exists():
        urlretrieve(url, path)
    return str(path)


def bake(name, values):
    # 2160 or 5760 pixel wide source. Average to the same pixel footprint.
    out = gdal.GetDriverByName('MEM').Create('', 1440, 720, 1, gdal.GDT_Int16)
    src = gdal.GetDriverByName('MEM').Create('', *values.shape[::-1], 1, gdal.GDT_Float32)
    src.GetRasterBand(1).WriteArray(values.astype(np.float32))
    gdal.RegenerateOverview(src.GetRasterBand(1), out.GetRasterBand(1), 'average')
    data = out.ReadAsArray()
    print(name, data.min(), data.max(), data.mean())
    data.astype('<i2').tofile(dest / (name + '.bin'))


for body in ['mercury', 'venus', 'earth']:
    path = fetch(body + '_10m_p.grd',
                 f'https://oceania.generic-mapping-tools.org/server/{body}/{body}_relief/{body}_relief_10m_p.grd')
    dataset = gdal.Open(path)
    assert dataset.GetGeoTransform()[0] == -180
    bake(body, dataset.ReadAsArray() * dataset.GetRasterBand(1).GetScale() + (dataset.GetRasterBand(1).GetOffset() or 0))

moon = fetch('moonheight', 'https://assets.science.nasa.gov/content/dam/science/cds/svs/a000000/a004700/a004720/ldem_16_uint.tif')
bake('moon', gdal.Open(moon).ReadAsArray() * 0.5 - 10000)
mars = fetch('megt90n000eb.img.raw', 'https://pds-geosciences.wustl.edu/mgs/mgs-m-mola-5-megdr-l3-v1/mgsl_300x/meg016/megt90n000eb.img')
bake('mars', np.roll(np.fromfile(mars, dtype='>i2').reshape(2880, 5760), 2880, axis=1))
