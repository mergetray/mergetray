UPDATE workflows
SET definition_json = replace(definition_json, 'Answer questions with reply_to_review_comment and leave them open.',
    'Answer questions with update_review_comment using commentId and reply only. Leave them open.'),
    revision = revision + 1
WHERE instr(definition_json, 'Answer questions with reply_to_review_comment and leave them open.') > 0;

UPDATE workflow_defaults
SET definition_json = replace(definition_json, 'Answer questions with reply_to_review_comment and leave them open.',
    'Answer questions with update_review_comment using commentId and reply only. Leave them open.')
WHERE instr(definition_json, 'Answer questions with reply_to_review_comment and leave them open.') > 0;
