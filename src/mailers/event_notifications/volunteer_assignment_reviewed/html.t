<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<title>Volunteer application update: {{ event.title | escape_html }}</title>
</head>
<body style="margin:0;padding:0;background-color:#ffffff;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="background-color:#ffffff;">
<tr><td align="left" style="padding:24px 16px;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:560px;width:100%;">
<tr><td align="left" style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Hi {{ recipient_name | escape_html }},</p>
{% if approved %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Good news: your volunteer application for <strong>{{ role_title | escape_html }}</strong> at <strong>{{ event.title | escape_html }}</strong> has been <strong>approved</strong>.</p>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">When</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Starts: {{ event.starts_at_local | escape_html }}<br>Ends: {{ event.ends_at_local | escape_html }}</div></div>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Where</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">{{ event.location_label | escape_html }}{% if event.venue_name %}<br>{{ event.venue_name | escape_html }}{% endif %}{% if event.venue_address %}<br>{{ event.venue_address | escape_html }}{% endif %}{% if event.venue_maps_url %}<br><a href="{{ event.venue_maps_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">Open in Google Maps</a>{% endif %}</div></div>
{% if briefing_note %}<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Briefing note from the organizers</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">{{ briefing_note | escape_html }}</div></div>{% endif %}
<table role="presentation" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 20px 0;"><tr><td align="center" bgcolor="#1a73e8" style="background-color:#1a73e8;border-radius:6px;height:44px;"><a href="{{ volunteer_url | escape_html }}" style="display:inline-block;padding:12px 24px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:20px;font-weight:bold;color:#ffffff;text-decoration:none;">View your assignment</a></td></tr></table>
{% else %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Thank you for offering to volunteer as <strong>{{ role_title | escape_html }}</strong> at <strong>{{ event.title | escape_html }}</strong>.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Unfortunately, we couldn't assign you to this volunteer role this time.</p>
{% if briefing_note %}<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Note from the organizers</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">{{ briefing_note | escape_html }}</div></div>{% endif %}
<table role="presentation" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 20px 0;"><tr><td align="center" bgcolor="#1a73e8" style="background-color:#1a73e8;border-radius:6px;height:44px;"><a href="{{ volunteer_url | escape_html }}" style="display:inline-block;padding:12px 24px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:20px;font-weight:bold;color:#ffffff;text-decoration:none;">View event page</a></td></tr></table>
{% endif %}
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Message us in the <a href="{{ contact_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">FCAJ Da Nang Facebook group</a>.</p>
<p style="margin:0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang</p>
</td></tr>
</table>
</td></tr></table>
</body>
</html>