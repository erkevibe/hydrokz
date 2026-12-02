-- M2: stream topology and DEM-derived head/slope fields.

ALTER TABLE hydro.streams
    ADD COLUMN hydriv_id bigint,
    ADD COLUMN next_down bigint,
    ADD COLUMN dist_dn_km double precision,
    ADD COLUMN main_riv bigint,
    ADD COLUMN head_5km_m double precision,
    ADD COLUMN slope_5km double precision,
    ADD COLUMN specific_runoff double precision,
    ADD COLUMN regime text;

CREATE INDEX streams_hydriv_idx ON hydro.streams (hydriv_id);
CREATE INDEX streams_next_down_idx ON hydro.streams (next_down);
CREATE INDEX streams_head_idx ON hydro.streams (head_5km_m DESC);
