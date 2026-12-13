import sys, numpy as np, rasterio
from rasterio.transform import from_origin
y, x = np.mgrid[0:1500, 0:2200].astype("float32")
z = 400*np.exp(-((x-700)**2+(y-600)**2)/90000) + 650*np.exp(-((x-1500)**2+(y-900)**2)/160000) + 25*np.sin(x/60)*np.cos(y/45) + 0.05*x
z[(x-1900)**2+(y-250)**2 < 200**2] = -9999
with rasterio.open(sys.argv[1],"w",driver="GTiff",width=2200,height=1500,count=1,dtype="float32",crs="EPSG:32631",transform=from_origin(500000,4983000,10,10),tiled=True,compress="zstd",nodata=-9999) as d: d.write(z.astype("float32"),1)
