<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<title>Reminder: {{ event.title | escape_html }}</title>
</head>
<body style="margin:0;padding:0;background-color:#ffffff;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="background-color:#ffffff;">
<tr><td align="left" style="padding:24px 16px;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:560px;width:100%;">
<tr><td align="left" style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Hi {{ recipient_name | escape_html }},</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;"><strong>{{ event.title | escape_html }}</strong> is <strong>coming up soon</strong>. We look forward to seeing you!</p>
{% if reconfirmation_confirmed %}<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#137333;"><strong>Seat confirmed:</strong> Thanks for confirming your attendance.</p>{% endif %}
{% if reconfirmation_pending %}<div style="margin:0 0 20px 0;padding:14px 16px;border:1px solid #dadce0;border-radius:6px;background-color:#f8f9fa;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:15px;line-height:22px;font-weight:bold;color:#202124;margin-bottom:6px;">Still coming? Please confirm your seat</div><p style="margin:0 0 12px 0;font-family:Arial,Helvetica,sans-serif;font-size:13px;line-height:19px;color:#5f6368;">Confirm your attendance or release your seat early so another member can take it.{% if auto_release_deadline_local %} Unconfirmed seats after {{ auto_release_deadline_local | escape_html }} are automatically released.{% endif %}</p><a href="{{ reconfirmation_confirm_url | escape_html }}" style="display:inline-block;margin:0 8px 8px 0;padding:10px 18px;background-color:#202124;color:#ffffff;border-radius:6px;font-family:Arial,Helvetica,sans-serif;font-size:13px;font-weight:bold;text-decoration:none;">Confirm my seat</a><a href="{{ reconfirmation_release_url | escape_html }}" style="display:inline-block;margin:0 0 8px 0;padding:10px 16px;border:1px solid #dadce0;color:#202124;border-radius:6px;font-family:Arial,Helvetica,sans-serif;font-size:13px;font-weight:bold;text-decoration:none;">Release my seat</a></div>{% endif %}
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">When</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Starts: {{ event.starts_at_local | escape_html }}<br>Ends: {{ event.ends_at_local | escape_html }}</div></div>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Where</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">{{ event.location_label | escape_html }}{% if event.venue_name %}<br>{{ event.venue_name | escape_html }}{% endif %}{% if event.venue_address %}<br>{{ event.venue_address | escape_html }}{% endif %}{% if event.venue_maps_url %}<br><a href="{{ event.venue_maps_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">Open in Google Maps</a>{% endif %}</div></div>
<div style="margin:0 0 20px 0;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">Your ticket</div><div style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Your ticket and, for online or hybrid events, the join link are on your event page. Please bring your QR ticket.</div></div>
<table role="presentation" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 20px 0;"><tr><td align="center" bgcolor="#1a73e8" style="background-color:#1a73e8;border-radius:6px;height:44px;"><a href="{{ ticket_url | escape_html }}" style="display:inline-block;padding:12px 24px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:20px;font-weight:bold;color:#ffffff;text-decoration:none;">View your ticket</a></td></tr></table>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Want the full details? <a href="{{ event_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">Open the event page</a>.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">If you can no longer come, please cancel early so someone else can take your place.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Enjoy the event!</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Message us in the <a href="{{ contact_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">FCAJ Da Nang Facebook group</a>.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;margin-bottom:0;">FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang</p>
</td></tr>
</table>
</td></tr></table>
</body>
</html>
