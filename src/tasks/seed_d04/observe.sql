WITH selected AS (
    SELECT id, pid = $1 AS is_a FROM events WHERE pid IN ($1, $2)
), people AS (
    SELECT p.user_id,
           bool_or(e.is_a) AS reg_a, bool_or(NOT e.is_a) AS reg_b,
           bool_or(e.is_a AND c.id IS NOT NULL) AS scan_a,
           bool_or(NOT e.is_a AND c.id IS NOT NULL) AS scan_b
    FROM selected e JOIN event_participations p ON p.event_id = e.id
    LEFT JOIN event_check_ins c ON c.event_id = p.event_id AND c.user_id = p.user_id
    WHERE p.participation_type = 'attendee' AND p.status = 'registered'
    GROUP BY p.user_id
)
SELECT jsonb_build_object(
    'registered', jsonb_build_object(
        'a_total', count(*) FILTER (WHERE reg_a), 'b_total', count(*) FILTER (WHERE reg_b),
        'both', count(*) FILTER (WHERE reg_a AND reg_b),
        'a_only', count(*) FILTER (WHERE reg_a AND NOT reg_b),
        'b_only', count(*) FILTER (WHERE reg_b AND NOT reg_a)),
    'checked_in', jsonb_build_object(
        'a_total', count(*) FILTER (WHERE scan_a), 'b_total', count(*) FILTER (WHERE scan_b),
        'both', count(*) FILTER (WHERE scan_a AND scan_b),
        'a_only', count(*) FILTER (WHERE scan_a AND NOT scan_b),
        'b_only', count(*) FILTER (WHERE scan_b AND NOT scan_a)),
    'participations', (SELECT count(*) FROM event_participations WHERE event_id IN (SELECT id FROM selected)),
    'check_ins', (SELECT count(*) FROM event_check_ins WHERE event_id IN (SELECT id FROM selected))
) AS observed FROM people
