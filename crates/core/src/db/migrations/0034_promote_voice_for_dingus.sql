-- Voice for Dingus is always available. Keep the other Alpha preferences.
UPDATE settings
SET alpha_features = (
    SELECT json_group_array(value)
    FROM json_each(settings.alpha_features)
    WHERE value <> 'voice_for_dingus'
);
