// SPDX-License-Identifier: GPL-3.0-or-later
// Query only the recipient's Object Push service. BlueZ obexd still owns
// the connection and all file I/O. No privileges or local SDP server needed.
#include <bluetooth/bluetooth.h>
#include <bluetooth/sdp.h>
#include <bluetooth/sdp_lib.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static int opp_channel(const sdp_record_t *record)
{
    sdp_list_t *classes = NULL, *protocols = NULL;
    int opp = 0;
    if (sdp_get_service_classes(record, &classes) < 0)
        return 0;
    for (sdp_list_t *p = classes; p; p = p->next)
        if (sdp_uuid_to_proto(p->data) == OBEX_OBJPUSH_SVCLASS_ID)
            opp = 1;
    sdp_list_free(classes, free);
    if (!opp || sdp_get_access_protos(record, &protocols) < 0)
        return 0;

    int channel = sdp_get_proto_port(protocols, RFCOMM_UUID);
    for (sdp_list_t *p = protocols; p; p = p->next)
        sdp_list_free(p->data, NULL);
    sdp_list_free(protocols, NULL);
    return channel >= 1 && channel <= 30 ? channel : 0;
}

int main(int argc, char **argv)
{
    bdaddr_t source, destination;
    if (argc != 3 || str2ba(argv[1], &source) || str2ba(argv[2], &destination))
        return 2;

    // Bound a synchronous SDP connect and query even if the peer disappears.
    alarm(6);
    sdp_session_t *session = sdp_connect(&source, &destination, SDP_RETRY_IF_BUSY);
    if (!session)
        return 1;

    uuid_t uuid;
    sdp_uuid16_create(&uuid, OBEX_OBJPUSH_SVCLASS_ID);
    sdp_list_t search = { .data = &uuid };
    uint16_t classes = SDP_ATTR_SVCLASS_ID_LIST, protocol = SDP_ATTR_PROTO_DESC_LIST;
    sdp_list_t last = { .data = &protocol };
    sdp_list_t attrs = { .data = &classes, .next = &last };
    sdp_list_t *records = NULL;
    int rc = sdp_service_search_attr_req(session, &search, SDP_ATTR_REQ_INDIVIDUAL,
                                         &attrs, &records);
    sdp_close(session);
    int channel = 0;
    for (sdp_list_t *p = records; p; p = p->next) {
        if (!rc && !channel)
            channel = opp_channel(p->data);
        sdp_record_free(p->data);
    }
    sdp_list_free(records, NULL);
    if (!channel)
        return 1;
    printf("%d\n", channel);
    return 0;
}
