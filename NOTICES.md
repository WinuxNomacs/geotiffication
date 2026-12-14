# Notices for the correction grids

The program contains grids that correct the positions of old surveys when coordinates are converted to a modern system. The
files are those of [PROJ-data](https://github.com/OSGeo/PROJ-data) 1.25.0, where each was converted to GeoTIFF.

| Country | File | Made by | Licence |
|---|---|---|---|
| Australia | `au_icsm_A66_National_13_09_01.tif` | Derived from work by ICSM | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Britain | `uk_os_OSTN15_NTv2_OSGBtoETRS.tif` | Derived from work by Ordnance Survey | [BSD 2-Clause](https://opensource.org/licenses/bsd-license.php) |
| Canada | `ca_nrc_ntv2_0.tif` | Derived from work by Natural Resources Canada | [Open Government Licence - Canada](https://open.canada.ca/en/open-government-licence-canada) |
| France | `fr_ign_ntf_r93.tif`, `fr_ign_gr3df97a.tif` | Derived from work by IGN France | [Open License](https://www.etalab.gouv.fr/wp-content/uploads/2014/05/Open_Licence.pdf) |
| Germany | `de_adv_BETA2007.tif` | Derived from work by AdV | Free redistribution is allowed and welcome |
| New Zealand | `nz_linz_nzgd2kgrid0005.tif` | Derived from work by Land Information New Zealand | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Spain | `es_ign_SPED2ETV2.tif` | Derived work from original IGN data SPED2ETV2.gsb. Copyright 2009, [IGN Spain](https://www.ign.es/) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| USA | `us_noaa_*.tif` | Derived from work by NOAA | Public domain |

**Changed:** `us_noaa_nadcon5_nad27_nad83_1986_conus.tif` and `us_noaa_nadcon5_nad27_nad83_1986_alaska.tif` have no values in
Canada, so that the Canadian grid is used there. The border is from [Natural Earth](https://www.naturalearthdata.com), in the
public domain.
