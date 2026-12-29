-- Dingus no longer says a quick reaction before answering a spoken turn (a
-- short sound plays instead), so the reactions kept in chats go too.
DELETE FROM session_items WHERE json_extract(item_json, '$.type') = 'acknowledgement';
