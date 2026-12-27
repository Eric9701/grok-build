package demo;

import java.util.Set;

public final class SphStoreInfoRequest {
    public final String brandCode;
    public final Set<String> storeCodes;

    public SphStoreInfoRequest(String brandCode, Set<String> storeCodes) {
        if (brandCode == null || brandCode.trim().isEmpty()) {
            throw new IllegalArgumentException("brandCode is required");
        }
        this.brandCode = brandCode;
        this.storeCodes = storeCodes;
    }
}
