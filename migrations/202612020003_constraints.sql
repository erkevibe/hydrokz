-- M5: protected areas, existing dams and validation reference.

ALTER TABLE sites.candidates
    ADD COLUMN dist_protected_km double precision,
    ADD COLUMN dist_dam_km double precision;

CREATE TABLE ref.hydro_plants (
    id bigserial PRIMARY KEY,
    name text NOT NULL,
    capacity_mw double precision,
    source text NOT NULL,
    geom geometry(Point, 4326) NOT NULL
);
CREATE INDEX hydro_plants_geom_idx ON ref.hydro_plants USING GIST (geom);

INSERT INTO ref.hydro_plants (name, capacity_mw, source, geom) VALUES
    ('Бухтарминская ГЭС', 750, 'manual', ST_SetSRID(ST_MakePoint(83.52, 49.62), 4326)),
    ('Усть-Каменогорская ГЭС', 331, 'manual', ST_SetSRID(ST_MakePoint(82.60, 49.95), 4326)),
    ('Шульбинская ГЭС', 702, 'manual', ST_SetSRID(ST_MakePoint(81.05, 50.32), 4326)),
    ('Капчагайская ГЭС', 364, 'manual', ST_SetSRID(ST_MakePoint(77.07, 43.87), 4326)),
    ('Мойнакская ГЭС', 300, 'manual', ST_SetSRID(ST_MakePoint(78.35, 43.63), 4326)),
    ('Шардаринская ГЭС', 100, 'manual', ST_SetSRID(ST_MakePoint(67.97, 41.25), 4326));
