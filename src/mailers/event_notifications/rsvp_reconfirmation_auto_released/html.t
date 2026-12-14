<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<title>Seat released: {{ event.title | escape_html }}</title>
</head>
<body style="margin:0;padding:0;background-color:#ffffff;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="background-color:#ffffff;">
<tr><td align="left" style="padding:24px 16px;">
<table role="presentation" width="100%" cellspacing="0" cellpadding="0" border="0" style="max-width:560px;width:100%;">
<tr><td align="left" style="font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Hi {{ recipient_name | escape_html }},</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Your RSVP for <strong>{{ event.title | escape_html }}</strong> was not confirmed before the event deadline ({{ deadline_hours | escape_html }} hours before start time), so your seat and admission ticket have been released.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">If your plans change and registration is still open, you can apply again from the <a href="{{ event_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">event page</a>.</p>
<p style="margin:0 0 20px 0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">Questions? Reach us in the <a href="{{ contact_url | escape_html }}" style="color:#1a73e8;text-decoration:underline;">FCAJ Da Nang Facebook group</a>.</p>
<p style="margin:0;font-family:Arial,Helvetica,sans-serif;font-size:14px;line-height:21px;color:#202124;">FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang</p>
</td></tr>
</table>
</td></tr></table>
</body>
</html>