---
title: Webhook sources
description: Receive a webhook on your Mac, connect it to a workflow, and check a delivery.
sidebar:
  order: 3
---

Choose **Automate → Nodes → New node → Trigger**. Name the event you want to receive, select **A webhook is received**, then choose **Next**.

## Match the sender’s settings

1. Under **Authentication**, choose the method the sending service supports. For **HMAC signature**, enter the **Signature header** that carries the hex HMAC-SHA256 of the request body. For **Bearer token**, the sender must supply the shared secret in its `Authorization: Bearer …` header.
2. Enter or generate a **Secret**. Under **Delivery ID**, choose **A header** or **A value in the body** if the sender provides a unique event ID. Retries with the same ID count once. **The body's hash** treats identical bodies as the same delivery.
3. Choose **Create trigger**. Copy the **URL** and **Secret** from **How to send**, and configure the sender to POST its JSON payload. Keep the secret in the sender’s authentication settings.

## Reach the listener

A sender on the same Mac can use the displayed URL directly. For an external service, run a tunnel to the listener on your Mac and give the sender the tunnel’s HTTPS URL with the same `/hooks/…` path. The installed release uses port `47321`, debug builds use `47322`, and isolated data directories use a temporary port. Use the address shown for your running instance.

Keep MergeTray running for deliveries. If the app reports that its port is occupied, identify the listener, free the port, and restart MergeTray. Ask the sender to redeliver any missed event.

## Check a delivery

Use the trigger in an enabled workflow, then send a test event from the service. Open **Deliveries** under the trigger. If nothing arrived, check the URL and the sender’s response. For an authentication failure, check the shared secret and signature or bearer header. If a delivery arrived without starting a run, compare its body with the trigger conditions and confirm the workflow is enabled. [Choose triggers and conditions](/docs/workflows/choose-triggers-and-conditions/)
