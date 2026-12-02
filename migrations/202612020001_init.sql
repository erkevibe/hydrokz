-- HydroKZ initial schema (M0).
-- Reference layers, hydrological network, candidate sites and pipeline bookkeeping.

CREATE EXTENSION IF NOT EXISTS postgis;

CREATE SCHEMA IF NOT EXISTS hydro;
CREATE SCHEMA IF NOT EXISTS sites;
CREATE SCHEMA IF NOT EXISTS ref;
CREATE SCHEMA IF NOT EXISTS etl;

-- ---------------------------------------------------------------------------
-- Reference layers
-- ---------------------------------------------------------------------------

CREATE TABLE ref.dams_existing (
    id bigserial PRIMARY KEY,
    name text,
    river text,
    country text,
    capacity_mw double precision,
    dam_height_m double precision,
    year_completed integer,
    source text NOT NULL DEFAULT 'GRanD',
    geom geometry(Point, 4326) NOT NULL
);
CREATE INDEX dams_existing_geom_idx ON ref.dams_existing USING GIST (geom);

CREATE TABLE ref.protected_areas (
    id bigserial PRIMARY KEY,
    name text NOT NULL,
    iucn_cat text,
    is_core boolean NOT NULL DEFAULT true,
    source text NOT NULL DEFAULT 'WDPA',
    geom geometry(MultiPolygon, 4326) NOT NULL
);
CREATE INDEX protected_areas_geom_idx ON ref.protected_areas USING GIST (geom);

CREATE TABLE ref.powerlines (
    id bigserial PRIMARY KEY,
    voltage_kv integer,
    operator text,
    source text NOT NULL DEFAULT 'OSM',
    geom geometry(MultiLineString, 4326) NOT NULL
);
CREATE INDEX powerlines_geom_idx ON ref.powerlines USING GIST (geom);

CREATE TABLE ref.roads (
    id bigserial PRIMARY KEY,
    highway text,
    surface text,
    source text NOT NULL DEFAULT 'OSM',
    geom geometry(MultiLineString, 4326) NOT NULL
);
CREATE INDEX roads_geom_idx ON ref.roads USING GIST (geom);

CREATE TABLE ref.settlements (
    id bigserial PRIMARY KEY,
    name text,
    population integer,
    place text,
    source text NOT NULL DEFAULT 'OSM',
    geom geometry(Point, 4326) NOT NULL
);
CREATE INDEX settlements_geom_idx ON ref.settlements USING GIST (geom);

CREATE TABLE ref.seismic (
    id bigserial PRIMARY KEY,
    pga_g double precision,
    source text NOT NULL DEFAULT 'GSHAP',
    geom geometry(MultiPolygon, 4326) NOT NULL
);
CREATE INDEX seismic_geom_idx ON ref.seismic USING GIST (geom);

-- ---------------------------------------------------------------------------
-- Hydrology
-- ---------------------------------------------------------------------------

CREATE TABLE hydro.streams (
    id bigserial PRIMARY KEY,
    geom geometry(MultiLineString, 4326) NOT NULL,
    strahler smallint,
    area_km2 double precision,
    q_mean double precision,
    q90 double precision,
    slope double precision,
    length_m double precision,
    transboundary boolean NOT NULL DEFAULT false
);
CREATE INDEX streams_geom_idx ON hydro.streams USING GIST (geom);
CREATE INDEX streams_area_idx ON hydro.streams (area_km2);

CREATE TABLE hydro.basins (
    id bigserial PRIMARY KEY,
    level integer NOT NULL,
    area_km2 double precision,
    geom geometry(MultiPolygon, 4326) NOT NULL
);
CREATE INDEX basins_geom_idx ON hydro.basins USING GIST (geom);

-- ---------------------------------------------------------------------------
-- Candidate sites
-- ---------------------------------------------------------------------------

CREATE TABLE sites.candidates (
    id bigserial PRIMARY KEY,
    geom geometry(Point, 4326) NOT NULL,
    stream_id bigint REFERENCES hydro.streams (id) ON DELETE SET NULL,
    river_name text,
    region text,
    h_net_m double precision,
    q_design double precision,
    q90 double precision,
    p_inst_mw double precision,
    p_firm_mw double precision,
    e_gwh double precision,
    reservoir_ha double precision,
    dist_grid_km double precision,
    dist_road_km double precision,
    dist_settlement_km double precision,
    protected_overlap boolean NOT NULL DEFAULT false,
    transboundary boolean NOT NULL DEFAULT false,
    score_total double precision,
    score_technical double precision,
    score_economic double precision,
    score_ecological double precision,
    score_social double precision,
    confidence text,
    status text NOT NULL DEFAULT 'candidate',
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX candidates_geom_idx ON sites.candidates USING GIST (geom);
CREATE INDEX candidates_score_idx ON sites.candidates (score_total DESC);
CREATE INDEX candidates_region_idx ON sites.candidates (region);

CREATE TABLE sites.constraints (
    id bigserial PRIMARY KEY,
    candidate_id bigint NOT NULL REFERENCES sites.candidates (id) ON DELETE CASCADE,
    kind text NOT NULL,
    distance_m double precision,
    note text,
    geom geometry(Geometry, 4326)
);
CREATE INDEX constraints_candidate_idx ON sites.constraints (candidate_id);

CREATE TABLE sites.reservoirs (
    candidate_id bigint NOT NULL REFERENCES sites.candidates (id) ON DELETE CASCADE,
    dam_h_m double precision NOT NULL,
    area_ha double precision,
    volume_m3 double precision,
    geom geometry(MultiPolygon, 4326),
    PRIMARY KEY (candidate_id, dam_h_m)
);

-- ---------------------------------------------------------------------------
-- Pipeline bookkeeping
-- ---------------------------------------------------------------------------

CREATE TABLE etl.runs (
    id bigserial PRIMARY KEY,
    stage text NOT NULL,
    status text NOT NULL,
    started_at timestamptz NOT NULL DEFAULT now(),
    finished_at timestamptz,
    stats jsonb
);
CREATE INDEX runs_stage_idx ON etl.runs (stage, started_at DESC);
