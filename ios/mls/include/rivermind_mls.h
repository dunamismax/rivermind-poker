// The C interface of the app's MLS member (ios/mls/src/ffi.rs), for Swift.
// A member is opaque and freed with rm_member_free; RmBytes handed out are
// freed with rm_bytes_free. A call returning int32_t gives 0 on success and 1
// with `error` set to a UTF-8 message otherwise.
#ifndef RIVERMIND_MLS_H
#define RIVERMIND_MLS_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct RmMember RmMember;

typedef struct {
    uint8_t *ptr;
    size_t len;
} RmBytes;

void rm_bytes_free(RmBytes bytes);
void rm_member_free(RmMember *member);

int32_t rm_member_create(const uint8_t *identity, size_t identity_len,
                         const uint8_t *group_id, size_t group_id_len,
                         const uint8_t *service, size_t service_len,
                         RmMember **member, RmBytes *group_info, RmBytes *error);

int32_t rm_member_join(const uint8_t *identity, size_t identity_len,
                       const uint8_t *group_info_data, size_t group_info_len,
                       const uint8_t *service, size_t service_len,
                       RmMember **candidate, RmBytes *commit, RmBytes *group_info,
                       RmBytes *error);

int32_t rm_member_commit(const RmMember *member, RmMember **candidate,
                         RmBytes *commit, RmBytes *group_info, RmBytes *error);

// 1 a proposal (removes: every pending leaf, little-endian u32s), 2 a commit
// (epoch), 3 this member was removed, 0 rejected (reason).
uint32_t rm_member_receive(RmMember *member, const uint8_t *message, size_t message_len,
                           uint64_t *epoch, RmBytes *removes, RmBytes *reason);

uint64_t rm_member_epoch(const RmMember *member);
uint32_t rm_member_leaf(const RmMember *member);
bool rm_member_active(const RmMember *member);
int64_t rm_member_commit_rank(const RmMember *member);
RmBytes rm_member_pending(const RmMember *member);
RmBytes rm_member_roster(const RmMember *member);
int32_t rm_member_base_key(const RmMember *member, RmBytes *key, RmBytes *error);
int32_t rm_member_authenticator(const RmMember *member, RmBytes *authenticator, RmBytes *error);

#endif
