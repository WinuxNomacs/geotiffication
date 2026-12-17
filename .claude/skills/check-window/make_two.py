# Two surveys of the same hills, and a project with both. Needs the Python package, so run it with the Python of crates/python/.venv.
import sys, numpy as np, geotiffy, rasterio
from rasterio.transform import from_origin
o=sys.argv[1]
y, x = np.mgrid[0:1500, 0:2200].astype("float32")
z = 400*np.exp(-((x-700)**2+(y-600)**2)/90000) + 650*np.exp(-((x-1500)**2+(y-900)**2)/160000) + 25*np.sin(x/60)*np.cos(y/45) + 0.05*x
for name,add in (("old",0),("new",150*np.exp(-((x-1100)**2+(y-750)**2)/20000)+120)):
    with rasterio.open(f"{o}/{name}.tif","w",driver="GTiff",width=2200,height=1500,count=1,dtype="float32",crs="EPSG:32631",transform=from_origin(500000,4983000,10,10),tiled=True,compress="zstd",nodata=-9999) as d: d.write((z+add).astype("float32"),1)
geotiffy.Project([geotiffy.Layer(f"{o}/new.tif"),geotiffy.Layer(f"{o}/old.tif")]).save(f"{o}/two.geotiffy")
