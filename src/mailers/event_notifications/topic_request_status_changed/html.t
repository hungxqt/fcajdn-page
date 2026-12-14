<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<title>Topic update: {{ topic_title | escape_html }}</title>
</head>
<body style="margin:0;padding:0;background-color:#ffffff;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="background-color:#ffffff;">
<tr><td align="left" style="padding:24px 16px;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:560px;width:100%;">
<tr><td align="left" style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Hi {{ recipient_name | escape_html }},</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">A community topic you submitted, upvoted, or volunteered to speak on has moved to <strong>{{ status_label | escape_html }}</strong>:</p>
<div style="margin:0 0 20px 0;padding:12px 16px;background-color:#f8f9fa;border-left:3px solid #1a73e8;"><div style="font-family:Arial,Helvetica,sans-serif;font-size:16px;line-height:24px;font-weight:bold;color:#202124;">{{ topic_title | escape_html }}</div>{% if event_title %}<div style="margin-top:6px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Linked event: {% if event_url %}<a href="{{ event_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">{{ event_title | escape_html }}</a>{% else %}{{ event_title | escape_html }}{% endif %}</div>{% endif %}{% if moderation_note %}<div style="margin-top:8px;font-family:Arial,Helvetica,sans-serif;font-size:13px;line-height:19px;color:#5f6368;">Organizer note: {{ moderation_note | escape_html }}</div>{% endif %}</div>
<table role="presentation" cellspacing="0" cellpadding="0" border="0" style="margin:0 0 16px 0;"><tr><td align="center" bgcolor="#1a73e8" style="background-color:#1a73e8;border-radius:6px;height:44px;"><a href="{{ primary_cta_url | escape_html }}" style="display:inline-block;padding:12px 24px;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:20px;font-weight:bold;color:#ffffff;text-decoration:none;">{{ primary_cta_label | escape_html }}</a></td></tr></table>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">View discussion &amp; status: <a href="{{ topic_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">{{ topic_url | escape_html }}</a></p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Message us in the <a href="{{ contact_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">FCAJ Da Nang Facebook group</a>.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang</p>
<p style="margin:0;font-family:Arial,Helvetica,sans-serif;font-size:12px;line-height:18px;color:#5f6368;">You're receiving this email because you follow this community topic.<br><a href="{{ preferences_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">Manage notifications</a> | <a href="{{ unsubscribe_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">Unsubscribe</a></p>
</td></tr>
</table>
</td></tr></table>
</body>
</html>