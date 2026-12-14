
-- geotiffication: which country's grid is used for NAD27 near the borders of the USA.
--
-- PROJ chooses a method by the rectangle around its area and the accuracy it is said to have. The rectangle around Canada
-- reaches down to 40 degrees north and the one around Cuba up to Florida, and both methods are said to be better than
-- the American one, so New York, Boston and Chicago would be 6 to 8 m off. So that the American grids come first where
-- they have values, and the others elsewhere:
-- * the American methods to WGS 84 use the NADCON5 grids, like those to NAD83: only these can have nodes without a value
--   (see border.rs);
-- * they are said to be slightly better than the Canadian one, 2.0 m, and the Cuban one slightly worse than them. 5.0 m is
--   stated for them, but 1.5 m for those of each state, which only refine them.
UPDATE grid_transformation SET accuracy = 1.9,
    (method_auth_name, method_code, method_name, grid_name, grid2_name) =
        (SELECT method_auth_name, method_code, method_name, grid_name, grid2_name
         FROM grid_transformation WHERE auth_name = 'EPSG' AND code = '8555')
WHERE auth_name = 'EPSG' AND code = '15851';
UPDATE grid_transformation SET accuracy = 1.9,
    (method_auth_name, method_code, method_name, grid_name, grid2_name) =
        (SELECT method_auth_name, method_code, method_name, grid_name, grid2_name
         FROM grid_transformation WHERE auth_name = 'EPSG' AND code = '8549')
WHERE auth_name = 'EPSG' AND code = '15864';
UPDATE helmert_transformation_table SET accuracy = 1.95 WHERE auth_name = 'EPSG' AND code = '15978';
