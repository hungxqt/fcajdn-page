<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<title>Updated: date or location changed for {{ event.title | escape_html }}</title>
</head>
<body style="margin:0;padding:0;background-color:#ffffff;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="background-color:#ffffff;">
<tr><td align="left" style="padding:24px 16px;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:560px;width:100%;">
<tr><td align="left" style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Hi {{ recipient_name | escape_html }},</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">The <strong>date or location</strong> of <strong>{{ event.title | escape_html }}</strong> has <strong>changed</strong>. Please check the new details below.</p>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">New time</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Starts: <strong>{{ event.starts_at_local | escape_html }}</strong><br>Ends: <strong>{{ event.ends_at_local | escape_html }}</strong>{% if previous_starts_at_local %}<br><span style="color:#5f6368;">Was: {{ previous_starts_at_local | escape_html }}</span>{% endif %}</div></div>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">New location</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">{{ event.location_label | escape_html }}{% if event.venue_name %}<br>{{ event.venue_name | escape_html }}{% endif %}{% if event.venue_address %}<br>{{ event.venue_address | escape_html }}{% endif %}{% if event.venue_maps_url %}<br><a href="{{ event.venue_maps_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">Open in Google Maps</a>{% endif %}{% if previous_venue_name %}<br><span style="color:#5f6368;">Was: {{ previous_venue_name | escape_html }}</span>{% endif %}</div></div>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Your registration and ticket are still valid. If the new plan doesn't work for you, please cancel early so someone else can take your place.</p>
<table role="presentation" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 20px 0;"><tr><td align="center" bgcolor="#1a73e8" style="background-color:#1a73e8;border-radius:6px;height:44px;"><a href="{{ ticket_url | escape_html }}" style="display:inline-block;padding:12px 24px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:20px;font-weight:bold;color:#ffffff;text-decoration:none;">View your ticket</a></td></tr></table>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;"><a href="{{ event_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">Open the event page</a> for the event details.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Message us in the <a href="{{ contact_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">FCAJ Da Nang Facebook group</a>.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;margin-bottom:0;">FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang</p>
</td></tr>
</table>
</td></tr></table>
</body>
</html>
