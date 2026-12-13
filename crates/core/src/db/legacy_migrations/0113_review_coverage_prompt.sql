-- Update the stock instructions wherever they still appear in review workflows.
UPDATE workflows
SET definition_json = replace(definition_json, 'Use mark_reviewed to report the files you actually inspected. Call complete_review only after finishing the review, even if there are no findings.',
    'Use report_review_coverage to report the files you actually inspected. Set complete to true only after finishing the review, even if there are no findings.'),
    revision = revision + 1
WHERE instr(definition_json, 'Use mark_reviewed to report the files you actually inspected. Call complete_review only after finishing the review, even if there are no findings.') > 0;

UPDATE workflow_defaults
SET definition_json = replace(definition_json, 'Use mark_reviewed to report the files you actually inspected. Call complete_review only after finishing the review, even if there are no findings.',
    'Use report_review_coverage to report the files you actually inspected. Set complete to true only after finishing the review, even if there are no findings.')
WHERE instr(definition_json, 'Use mark_reviewed to report the files you actually inspected. Call complete_review only after finishing the review, even if there are no findings.') > 0;
