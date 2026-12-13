-- An external item (such as an issue) may now link to several streams, and a
-- stream may link several items. A stream still links a given item only once.
DROP INDEX stream_links_external;
CREATE INDEX stream_links_external ON stream_links (kind, external_id);
CREATE UNIQUE INDEX stream_links_stream_external ON stream_links (stream_id, kind, external_id);
