-- health.sql: can this capture be trusted, and what did recording cost?
-- Read it first. The other queries show what the capture holds.

-- 1. The verdict.
SELECT
    CASE
        WHEN state.value IS NULL THEN 'unfinished'
        WHEN lost.rows > 0 THEN 'partial'
        ELSE state.value
    END AS recording,
    CASE
        WHEN state.value IS NULL THEN 'still being recorded, or stopped by force; what it holds is right as far as it goes'
        WHEN lost.rows > 0 THEN lost.rows || ' rows were left out because the writer fell behind'
        WHEN state.value = 'complete' THEN 'the run ended normally and nothing was lost'
        WHEN state.value = 'failed' THEN 'a step could not be carried out, so the run ended early'
        WHEN state.value = 'crashed' THEN 'the application crashed, which ended the run early'
        WHEN state.value = 'unusable' THEN 'the application refused what the steps ask for'
        ELSE 'the application or the host stopped on a defect'
    END AS meaning
FROM (SELECT 1)
LEFT JOIN metadata AS state ON state.key = 'final_state'
JOIN (SELECT COALESCE(SUM(omitted), 0) AS rows FROM measurement_status) AS lost;

-- 2. What is not in it, and why.
SELECT family AS missing, status, reason, omitted
FROM measurement_status WHERE status <> 'complete' ORDER BY status, family;

-- 3. What was recorded, and on what.
SELECT key, value FROM metadata WHERE key <> 'final_state' ORDER BY rowid;

-- 4. What recording cost.
SELECT rows_written, transactions, queue_high_water AS most_rows_waiting,
       ROUND(writer_active_ns / 1e6, 2) AS writer_ms
FROM recorder_health;
